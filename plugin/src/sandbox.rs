//! The process that runs one plugin once.
//!
//! The daemon starts it with no environment and stops it when its time is
//! up. The plugin itself is a WebAssembly component: it reaches nothing but
//! its own memory and the functions of `wit/plugin.wit`, which ask the
//! daemon.

use crate::protocol::{Answer, Ended, Fetch, Input, Order, Said};
use anyhow::{Context, Result, anyhow, ensure};
#[cfg(not(target_os = "macos"))]
use nix::sys::resource::{Resource, setrlimit};
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};
use wasmtime::{
    Config, Engine, ResourceLimiter, Store,
    component::{Component, HasSelf, Linker},
};

mod bindings {
    wasmtime::component::bindgen!({ path: "wit", world: "step" });
}

use bindings::{
    Step,
    amaru::plugin::{host, types},
};

/// The argument that makes the daemon's program run a plugin instead.
pub const ARGUMENT: &str = "plugin-host";
/// The most memory a plugin may take, in all its memories and tables.
const MAX_MEMORY: usize = 128 * 1024 * 1024;
/// What an entry of a table takes.
const ENTRY: usize = 16;
/// How many instances, memories and tables a plugin may have, of each.
const MAX_PARTS: usize = 100;
/// The seconds after which the process ends by itself, in case the daemon died
/// and no longer stops it: more than loading and the longest step take.
const LIFE: u32 = 15 * 60;

/// The most memory the whole process may take. Compiling a file takes much more
/// than running it, and depends on what is in it. On macOS there is none: see
/// [`limit_memory`].
#[cfg(not(target_os = "macos"))]
const MAX_PROCESS: u64 = 1024 * 1024 * 1024;

/// Counts what a plugin takes; one that wants too much stops.
#[derive(Debug, Default)]
struct Limits {
    taken: usize,
}

impl Limits {
    fn take(&mut self, more: usize) -> wasmtime::Result<bool> {
        let taken = self.taken.saturating_add(more);
        if taken > MAX_MEMORY {
            return Err(wasmtime::Error::msg(format!(
                "it wants more memory than the {} MB that a plugin may take",
                MAX_MEMORY >> 20
            )));
        }
        self.taken = taken;
        Ok(true)
    }
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.take(desired.saturating_sub(current))
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.take(desired.saturating_sub(current).saturating_mul(ENTRY))
    }

    fn instances(&self) -> usize {
        MAX_PARTS
    }

    fn tables(&self) -> usize {
        MAX_PARTS
    }

    fn memories(&self) -> usize {
        MAX_PARTS
    }
}

/// The daemon's end of the conversation.
struct Daemon<R, W> {
    from: R,
    to: W,
}

impl<R: BufRead, W: Write> Daemon<R, W> {
    fn say(&mut self, said: &Said) -> Result<()> {
        let mut line = serde_json::to_vec(said)?;
        line.push(b'\n');
        self.to.write_all(&line)?;
        Ok(self.to.flush()?)
    }

    fn read<T: serde::de::DeserializeOwned>(&mut self) -> Result<T> {
        let mut line = String::new();
        let read = self.from.read_line(&mut line)?;
        ensure!(read > 0, "the daemon is gone");
        Ok(serde_json::from_str(&line)?)
    }

    /// What to do, and the plugin to do it with.
    fn order(&mut self) -> Result<(Order, Vec<u8>)> {
        let order: Order = self.read()?;
        let mut file = vec![0; order.size];
        self.from.read_exact(&mut file)?;
        Ok((order, file))
    }
}

/// What the functions of the plugin work with.
struct State<R, W> {
    daemon: Daemon<R, W>,
    limits: Limits,
}

impl<R: BufRead, W: Write> types::Host for State<R, W> {}

impl<R: BufRead, W: Write> host::Host for State<R, W> {
    fn log(&mut self, message: String) {
        // The daemon that no longer listens also stops this process.
        let _ = self.daemon.say(&Said::Log(message));
    }

    fn now(&mut self) -> f64 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        since.map_or(0.0, |d| (d.as_secs_f64() * 1000.0).floor())
    }

    fn fetch(&mut self, request: host::Request) -> Result<host::Response, String> {
        let ask = Said::Fetch(Fetch {
            host: request.host,
            method: request.method,
            path: request.path,
            headers: pairs(request.headers),
            body: request.body,
        });
        let answer: Result<Answer> = self.daemon.say(&ask).and_then(|()| self.daemon.read());
        let response = answer.map_err(|e| format!("{e:#}"))??;
        let header = |(name, value)| host::Header { name, value };
        Ok(host::Response {
            status: response.status,
            headers: response.headers.into_iter().map(header).collect(),
            body: response.body,
        })
    }
}

fn pairs(headers: Vec<host::Header>) -> Vec<(String, String)> {
    headers.into_iter().map(|h| (h.name, h.value)).collect()
}

fn given(input: Input) -> types::Input {
    let t = input.ticket;
    types::Input {
        ticket: types::Ticket {
            repo: t.repo,
            number: t.number,
            title: t.title,
            url: t.url,
            pull_request: t.pull_request,
        },
        config: input.config,
    }
}

/// Load a plugin, and run it when the order has an input for it.
fn run<R, W>(mut daemon: Daemon<R, W>) -> Result<()>
where
    R: BufRead + 'static,
    W: Write + 'static,
{
    let (order, file) = daemon.order()?;
    let engine = Engine::new(&Config::new()).map_err(|e| anyhow!("{e:#}"))?;
    let mut store = Store::new(
        &engine,
        State {
            daemon,
            limits: Limits::default(),
        },
    );
    store.limiter(|state| &mut state.limits);

    let step = match load(&engine, &mut store, &file) {
        Ok(step) => step,
        Err(e) => return store.data_mut().daemon.say(&Said::Broke(format!("{e:#}"))),
    };
    // The time that the step allows starts now.
    store.data_mut().daemon.say(&Said::Ready)?;
    let Some(input) = order.input else {
        return Ok(());
    };
    let said = match step.call_run(&mut store, &given(input)) {
        Ok(outcome) => Said::Ended(told(outcome)),
        // What is around it are addresses in the file.
        Err(e) => Said::Broke(e.root_cause().to_string()),
    };
    store.data_mut().daemon.say(&said)
}

fn load<R, W>(
    engine: &Engine,
    store: &mut Store<State<R, W>>,
    file: &[u8],
) -> wasmtime::Result<Step>
where
    R: BufRead + 'static,
    W: Write + 'static,
{
    let component = Component::new(engine, file)?;
    let mut linker = Linker::new(engine);
    Step::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)?;
    Step::instantiate(store, &component, &linker)
}

fn told(outcome: types::Outcome) -> Ended {
    match outcome {
        types::Outcome::Completed(outputs) => Ended::Completed(outputs),
        types::Outcome::Failed(why) => Ended::Failed(why),
        types::Outcome::Blocked(why) => Ended::Blocked(why),
    }
}

/// Limit the memory of the whole process to [`MAX_PROCESS`]. A failure stops
/// the process: the limit is part of the sandbox.
#[cfg(not(target_os = "macos"))]
fn limit_memory() -> Result<()> {
    setrlimit(Resource::RLIMIT_DATA, MAX_PROCESS, MAX_PROCESS)
        .context("cannot limit the memory of the process")
}

/// On macOS the process runs without a memory limit of its own, by decision:
/// macOS refuses with `EINVAL` every lower `RLIMIT_DATA` or `RLIMIT_AS`,
/// whatever the value, so no resource limit bounds memory there. The plugin's
/// memories and tables are still capped by [`Limits`], its time by `LIFE` and
/// the daemon's timeout, and its file by the daemon. Only compiling the file
/// is unbounded. The daemon says so in its log.
#[cfg(target_os = "macos")]
const fn limit_memory() -> Result<()> {
    Ok(())
}

/// Tell the daemon why the plugin cannot run before the conversation starts:
/// what goes to the standard error never reaches it.
fn refuse(to: impl Write, error: &anyhow::Error) -> Result<()> {
    let mut daemon = Daemon {
        from: std::io::empty(),
        to,
    };
    daemon.say(&Said::Broke(format!("{error:#}")))
}

fn limited_run() -> Result<()> {
    let ready =
        limit_memory().and_then(|()| File::open("/dev/stdin").context("cannot read the plugin"));
    let stdin = match ready {
        Ok(stdin) => stdin,
        Err(e) => {
            // The daemon reads this after the order it wrote.
            let _ = refuse(std::io::stdout(), &e);
            return Err(e);
        }
    };
    run(Daemon {
        from: BufReader::new(stdin),
        to: std::io::stdout(),
    })
}

/// Run the plugin that the daemon gives this process on its standard input.
pub fn main() -> ExitCode {
    nix::unistd::alarm::set(LIFE);
    match limited_run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
