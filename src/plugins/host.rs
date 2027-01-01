//! Running a plugin in a process of its own: this program again, with the
//! argument `plugin-host` and none of the daemon's environment. The process
//! gets the plugin file, never a secret, and is killed when its time is up.

use super::gate::{Gate, MAX_REQUESTS, only_reads};
use crate::process::{self, Cancel};
use amaru_plugin::{
    protocol::{Answer, Ended, Fetch, Input, Order, Said},
    sandbox::ARGUMENT,
};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    time::timeout,
};

/// How long loading a plugin may take, before the time of its step starts.
const LOADING: Duration = Duration::from_secs(60);
/// How often a run that was told to stop looks whether its ticket is over.
const LOOK: Duration = Duration::from_millis(500);
/// The longest line the process may send: a request with a full body, escaped.
const MAX_LINE: u64 = 8 * 1024 * 1024;
/// How many log lines of a run are kept, and how long each may be.
const MAX_LOG: usize = 100;
const MAX_LOG_LINE: usize = 1_000;

/// The program that runs plugins: the one that runs now, also when an update
/// replaced its file.
pub fn program() -> PathBuf {
    let running = PathBuf::from("/proc/self/exe");
    if running.exists() {
        return running;
    }
    std::env::current_exe().unwrap_or_else(|_| "amaru".into())
}

/// A request a plugin sent, for the ticket's events. No body, header or query.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Sent {
    pub method: String,
    pub host: String,
    pub path: String,
    /// None when no answer came, also because the step was over first.
    pub status: Option<u16>,
    pub error: Option<String>,
}

impl Sent {
    fn new(fetch: &Fetch) -> Self {
        Self {
            method: short(&fetch.method),
            host: short(&fetch.host),
            path: short(fetch.path.split('?').next().unwrap_or_default()),
            status: None,
            error: None,
        }
    }
}

fn short(text: &str) -> String {
    process::tail(text, MAX_LOG_LINE)
}

/// How a plugin ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub ended: Ended,
    pub log: Vec<String>,
    pub sent: Vec<Sent>,
}

/// One run of a plugin.
pub struct Call<'a> {
    pub program: &'a std::path::Path,
    pub file: &'a [u8],
    pub input: Input,
    pub timeout: Duration,
    /// Stops the run, but not after a request that may have changed something:
    /// then only `over` does.
    pub cancel: Option<Cancel>,
    /// Whether nothing of the ticket goes on.
    pub over: &'a (dyn Fn() -> bool + Sync),
    /// Called before the first request that may change something is sent.
    pub before_write: &'a (dyn Fn(&Sent) -> Result<()> + Sync),
}

impl std::fmt::Debug for Call<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call").finish_non_exhaustive()
    }
}

/// The process of a plugin, and both ends of the conversation.
struct Process {
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    /// Killed when dropped.
    _child: Child,
}

/// What the process said instead of an answer that makes sense.
const NONSENSE: &str = "the process of the plugin stopped";

/// Say once in the daemon log that plugins run here without the memory limit
/// of their process: macOS refuses every one (`amaru_plugin::sandbox`).
#[cfg(target_os = "macos")]
fn tell_unlimited() {
    static TOLD: std::sync::Once = std::sync::Once::new();
    TOLD.call_once(|| {
        amaru_support::log(
            "plugins run without the 1 GB memory limit of their process: macOS refuses it; \
             compiling a plugin has no memory limit, but its own memory is still capped \
             at 128 MB and its time is bounded",
        );
    });
}

impl Process {
    async fn start(program: &std::path::Path) -> Result<Self> {
        #[cfg(target_os = "macos")]
        tell_unlimited();
        let program = program.to_str().context("the program has no UTF-8 path")?;
        let mut child = process::spawn_bare(program, &[ARGUMENT]).await?;
        let to = child.stdin.take().context("the process has no stdin")?;
        let from = child.stdout.take().context("the process has no stdout")?;
        Ok(Self {
            to,
            from: BufReader::new(from),
            _child: child,
        })
    }

    async fn tell(&mut self, value: &(impl Serialize + Sync)) -> Result<()> {
        let mut line = serde_json::to_vec(value)?;
        line.push(b'\n');
        self.to.write_all(&line).await?;
        Ok(self.to.flush().await?)
    }

    async fn order(&mut self, file: &[u8], input: Option<Input>) -> Result<()> {
        let size = file.len();
        self.tell(&Order { size, input }).await?;
        self.to.write_all(file).await?;
        Ok(self.to.flush().await?)
    }

    /// The next thing the process says; one that says nothing more, or nothing
    /// that makes sense, broke.
    async fn hear(&mut self) -> Said {
        let mut line = Vec::new();
        let mut limited = (&mut self.from).take(MAX_LINE);
        let read = limited.read_until(b'\n', &mut line).await;
        let said = read.ok().and_then(|_| serde_json::from_slice(&line).ok());
        said.unwrap_or_else(|| Said::Broke(NONSENSE.to_owned()))
    }

    /// Give the process its order and wait until the plugin is loaded, or why
    /// it is not.
    async fn load(&mut self, file: &[u8], input: Option<Input>) -> Result<(), String> {
        let loaded = timeout(LOADING, async {
            // A process that stopped does not take all of it: it says why.
            let _ = self.order(file, input).await;
            self.hear().await
        });
        match loaded.await {
            Ok(Said::Ready) => Ok(()),
            Ok(Said::Broke(why)) => Err(why),
            Ok(_) => Err(NONSENSE.to_owned()),
            Err(_) => Err(format!("it did not load in {}s", LOADING.as_secs())),
        }
    }
}

/// Whether a plugin file can run here; the inner error says why it cannot.
pub async fn check(program: &std::path::Path, file: &[u8]) -> Result<Result<(), String>> {
    let mut process = Process::start(program).await?;
    Ok(Box::pin(process.load(file, None)).await)
}

/// What a run did so far.
#[derive(Default)]
struct Record {
    log: Vec<String>,
    sent: Vec<Sent>,
    /// How many requests the plugin asked for, also those not in `sent`.
    requests: usize,
}

impl Record {
    fn log(&mut self, line: &str) {
        if self.log.len() < MAX_LOG {
            self.log.push(short(line));
        }
    }

    /// Keep a request before it is sent. The first one too many is kept as
    /// well, and says why it was refused.
    fn asked(&mut self, fetch: &Fetch) {
        if self.sent.len() <= MAX_REQUESTS {
            self.sent.push(Sent::new(fetch));
        }
    }

    fn answered(&mut self, number: usize, answer: &Answer) {
        if let Some(sent) = self.sent.get_mut(number) {
            sent.status = answer.as_ref().ok().map(|a| a.status);
            sent.error = answer.as_ref().err().map(|e| short(e));
        }
    }

    fn ran(self, ended: Ended) -> Ran {
        Ran {
            ended,
            log: self.log,
            sent: self.sent,
        }
    }
}

/// Run a plugin. An error means that the daemon could not run it; what goes
/// wrong in the plugin is a failure it [`Ran`] into.
pub async fn run(call: Call<'_>, gate: &mut Gate<'_>) -> Result<Ran> {
    let mut record = Record::default();
    let wrote = AtomicBool::new(false);
    let ended = {
        tokio::select! {
            ended = Box::pin(talk(&call, gate, &mut record, &wrote)) => ended?,
            () = stopped(&call, &wrote) => bail!("the ticket was told to stop"),
        }
    };
    Ok(record.ran(ended))
}

/// Wait until the run has to stop. One that sent something is left to end by
/// itself, when only the ticket's next step waits for it: stopped halfway, a
/// person would have to find out what it did.
async fn stopped(call: &Call<'_>, wrote: &AtomicBool) {
    process::cancelled(call.cancel.clone()).await;
    while wrote.load(Ordering::Relaxed) && !(call.over)() {
        tokio::time::sleep(LOOK).await;
    }
}

async fn talk(
    call: &Call<'_>,
    gate: &mut Gate<'_>,
    record: &mut Record,
    wrote: &AtomicBool,
) -> Result<Ended> {
    let mut process = Process::start(call.program).await?;
    if let Err(why) = Box::pin(process.load(call.file, Some(call.input.clone()))).await {
        return Ok(Ended::Failed(format!("the plugin cannot run: {why}")));
    }
    let talk = async {
        loop {
            match process.hear().await {
                Said::Log(line) => record.log(&line),
                Said::Fetch(fetch) => {
                    let answer =
                        Box::pin(answer(call, gate, (&mut *record, wrote), &fetch)).await?;
                    // A process that is gone says so in the next round.
                    let _ = process.tell(&answer).await;
                }
                Said::Ended(ended) => return Ok(ended),
                Said::Broke(why) => {
                    return Ok(Ended::Failed(format!("the plugin stopped: {why}")));
                }
                Said::Ready => return Ok(Ended::Failed(NONSENSE.to_owned())),
            }
        }
    };
    match timeout(call.timeout, talk).await {
        Ok(ended) => ended,
        Err(_) => Ok(Ended::Failed(format!(
            "the plugin did not finish in {} seconds",
            call.timeout.as_secs()
        ))),
    }
}

/// Send the request of a plugin, if it may.
async fn answer(
    call: &Call<'_>,
    gate: &mut Gate<'_>,
    (record, wrote): (&mut Record, &AtomicBool),
    fetch: &Fetch,
) -> Result<Answer> {
    let number = record.requests;
    record.requests += 1;
    record.asked(fetch);
    let answer = match gate.check(fetch) {
        Err(why) => Err(why),
        Ok(request) => {
            if !only_reads(fetch) && !wrote.load(Ordering::Relaxed) {
                (call.before_write)(&Sent::new(fetch))?;
                wrote.store(true, Ordering::Relaxed);
            }
            gate.send(&request).await
        }
    };
    record.answered(number, &answer);
    Ok(answer)
}

#[cfg(test)]
mod tests;
