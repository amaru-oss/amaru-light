//! Runs the programs of operations, and stores how each ended.

use crate::{
    adapters::scratch::Scratch,
    domain::{
        Answer, Begin, Command, Input, Operation, OperationRecords, OperationState, Operations,
        Outcome, Program, Proof, Reason, Refusal, Render, SecretName, SecretValue, Subject,
        Variable,
    },
    settings::{DATABASE_URL_ENV, KEY_FILE_ENV},
};
use amaru_support::{
    lock, npm, process,
    terminal::{self, End, News, Tell, Terminal},
};
use anyhow::{Context, Result, anyhow};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Notify, task::JoinSet};

mod folders;
mod proof;

pub use folders::Folders;
#[cfg(test)]
mod tests;

const NO_INPUT: &str = "this operation takes no input";

/// The least characters of a line that is hidden in the output. To hide a
/// shorter one, such as a choice in a menu, would leave nothing to read.
const HIDDEN: usize = 4;

/// The variables of Runtime that no program gets, as it keeps its secrets with
/// them.
const OWN: [&str; 2] = [DATABASE_URL_ENV, KEY_FILE_ENV];

/// How long to wait before an end is stored again that could not be.
const PAUSE: Duration = Duration::from_secs(1);

/// Finds the value of a secret; `None` when there is none with that name.
pub type FindSecret =
    Arc<dyn for<'a> Fn(&'a SecretName) -> Answer<'a, Option<SecretValue>> + Send + Sync>;

/// Gets what went wrong with a record: the operation, and why.
pub type Report = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// A program that runs.
#[derive(Clone)]
struct Live {
    terminal: Arc<Terminal>,
    input: Input,
}

#[derive(Default)]
struct Running {
    by_id: HashMap<String, Live>,
    /// Those that were cancelled before their program was there.
    cancelled: HashSet<String>,
    /// Each waits for the end of one program, and stores it.
    ends: JoinSet<()>,
    stopping: bool,
}

/// The programs that run now. A clone has the same ones.
#[derive(Clone)]
pub struct Programs {
    records: Arc<dyn OperationRecords>,
    /// The folder with a folder for each account.
    accounts: Folders,
    secret: FindSecret,
    report: Report,
    running: Arc<Mutex<Running>>,
}

/// The variables of a program.
struct Surroundings {
    variables: BTreeMap<String, String>,
    /// Those of Runtime that it does not get.
    without: Vec<&'static str>,
    /// The values in `variables` that are secret.
    secrets: Vec<SecretValue>,
}

/// Tells `ended` about the end of a program.
fn tell(ended: &Arc<Notify>) -> Tell {
    let ended = Arc::clone(ended);
    Box::new(move |news| {
        if news == News::Ended {
            ended.notify_one();
        }
    })
}

impl Programs {
    pub fn new(
        records: Arc<dyn OperationRecords>,
        accounts: Folders,
        secret: FindSecret,
        report: Report,
    ) -> Self {
        Self {
            records,
            accounts,
            secret,
            report,
            running: Arc::default(),
        }
    }

    /// Ask every program to end, also those that start later.
    pub fn halt(&self) {
        let mut running = lock(&self.running);
        running.stopping = true;
        running.by_id.values().for_each(|one| one.terminal.stop());
    }

    /// End every program, and wait until that is stored. Nothing may start
    /// another one.
    pub async fn stop(&self) {
        self.halt();
        let mut ends = std::mem::take(&mut lock(&self.running).ends);
        while ends.join_next().await.is_some() {}
    }

    /// Run `program` for the operation `id`, which is stored as running.
    async fn run(&self, id: String, program: Program) {
        let ended = Arc::new(Notify::new());
        match self.launch(&program, &ended).await {
            Ok(terminal) => self.follow(id, program, terminal, ended),
            Err(why) => {
                let why = failed("not_started", format!("{why:#}"));
                let programs = self.clone();
                let end = async move { programs.end(&id, why, String::new()).await };
                lock(&self.running).ends.spawn(end);
            }
        }
    }

    /// The variables of `program`, whose account has its sign-in in `place`.
    async fn surroundings(&self, program: &Program, place: Option<&Path>) -> Result<Surroundings> {
        let (mut variables, secrets) = self.variables(&program.variables).await?;
        let mut without = OWN.to_vec();
        if let (Some(folder), Some(place)) = (&program.folder, place) {
            let path = place
                .to_str()
                .context("the path of the state folder is not UTF-8")?;
            variables.insert(folder.variable.clone(), path.to_owned());
            without.extend(folder.without);
        }
        Ok(Surroundings {
            variables,
            without,
            secrets,
        })
    }

    async fn launch(&self, program: &Program, ended: &Arc<Notify>) -> Result<Arc<Terminal>> {
        let place = match &program.folder {
            Some(folder) => Some(self.accounts.make(&folder.account).await?),
            None => None,
        };
        let Surroundings {
            variables,
            without,
            secrets,
        } = self.surroundings(program, place.as_deref()).await?;
        let (command, arguments) = program.line.split_first().context("there is no command")?;
        let mut command = terminal::program(command, arguments, &variables);
        command.stdin(match program.input {
            Input::Nothing => Stdio::null(),
            Input::Lines | Input::Secret => Stdio::piped(),
        });
        for name in &without {
            command.env_remove(name);
        }
        // Only npm reads it.
        if let Some(prefix) = npm::prefix(|name| variable(&variables, name)) {
            command.env(npm::PREFIX_VARIABLE, prefix);
        }
        let proof = program.proof.clone();
        let then = proof.map(|proof| proof::after(proof, variables, &without));
        let terminal = Terminal::start(&mut command, then, Some(tell(ended)))?;
        terminal.hide(secrets.iter().map(SecretValue::reveal));
        Ok(terminal)
    }

    /// Ask an agent CLI who is signed in. An account that never signed in has no
    /// folder, and does not get one by this.
    async fn ask(&self, program: Program, signed_out: Option<&'static str>) -> Result<bool> {
        let own = match &program.folder {
            Some(folder) => self.accounts.find(&folder.account).await?,
            None => None,
        };
        let empty = match own {
            None => Some(Scratch::new()?),
            Some(_) => None,
        };
        let place = own.as_deref().or(empty.as_ref().map(Scratch::path));
        let around = self.surroundings(&program, place).await?;
        let without = around.without.into_iter().map(ToOwned::to_owned).collect();
        proof::is_signed_in(program.line, signed_out, (around.variables, without)).await
    }

    fn live(&self, id: &str) -> Option<Live> {
        lock(&self.running).by_id.get(id).cloned()
    }

    /// The values of `given`, and which of them are secret.
    async fn variables(
        &self,
        given: &BTreeMap<String, Variable>,
    ) -> Result<(BTreeMap<String, String>, Vec<SecretValue>)> {
        let mut variables = BTreeMap::new();
        let mut secrets = Vec::new();
        for (name, value) in given {
            let value = match value {
                Variable::Plain(value) => value.clone(),
                Variable::Secret(secret) => {
                    let found = (self.secret)(secret).await.map_err(|e| {
                        (self.report)("readSecret", &format!("{secret}: {e:?}"));
                        anyhow!("the secret {secret} cannot be read")
                    });
                    let found = found?.with_context(|| format!("there is no secret {secret}"))?;
                    secrets.push(found.clone());
                    found.reveal().to_owned()
                }
            };
            variables.insert(name.clone(), value);
        }
        Ok((variables, secrets))
    }

    /// Store the end of `terminal` when it comes.
    fn follow(&self, id: String, program: Program, terminal: Arc<Terminal>, ended: Arc<Notify>) {
        let mut running = lock(&self.running);
        // Forget the tasks that are done.
        while running.ends.try_join_next().is_some() {}
        let live = Live {
            terminal: Arc::clone(&terminal),
            input: program.input,
        };
        running.by_id.insert(id.clone(), live);
        if running.stopping || running.cancelled.remove(&id) {
            terminal.stop();
        }
        let programs = self.clone();
        running.ends.spawn(async move {
            ended.notified().await;
            let view = terminal.view();
            let (end, why) = view.end.unwrap_or((End::Finished, String::new()));
            let outcome = programs.outcome(&end, why, program.proof.as_ref());
            programs.end(&id, outcome, view.output).await;
            // Later than the record, so that it is always in one of the two.
            lock(&programs.running).by_id.remove(&id);
        });
    }

    /// How it ended. `why` is what its proof found wrong.
    fn outcome(&self, end: &End, why: String, proof: Option<&Proof>) -> Ended {
        match end {
            End::Finished => match proof {
                Some(proof) if !why.is_empty() => failed(proof::code(proof), why),
                _ => (OperationState::Succeeded, None),
            },
            End::Stopped if lock(&self.running).stopping => interrupted(),
            End::Stopped => (OperationState::Cancelled, None),
            End::TimedOut => failed("timed_out", end.to_string()),
            End::Code(_) | End::Signal | End::Lost(_) => failed("command_failed", end.to_string()),
        }
    }

    async fn end(&self, id: &str, (state, reason): Ended, output: String) {
        let outcome = Outcome {
            state,
            output,
            reason,
        };
        // Until it is stored, nothing else can run for the same record.
        while let Err(e) = self.records.end(id, outcome.clone()).await {
            (self.report)("endOperation", &format!("{id}: {e:?}"));
            if lock(&self.running).stopping {
                // The next start ends it.
                return;
            }
            tokio::time::sleep(PAUSE).await;
        }
    }
}

type Ended = (OperationState, Option<Reason>);

fn failed(code: &str, message: String) -> Ended {
    let code = code.to_owned();
    (OperationState::Failed, Some(Reason { code, message }))
}

fn interrupted() -> Ended {
    (OperationState::Failed, Some(cut_off()))
}

/// Why an operation failed that ran when Runtime stopped.
pub fn cut_off() -> Reason {
    Reason {
        code: "interrupted".to_owned(),
        message: "Runtime stopped while it ran".to_owned(),
    }
}

/// A variable that is not empty, as a program gets it.
fn variable(given: &BTreeMap<String, String>, name: &str) -> Option<OsString> {
    let found = given.get(name).map(OsString::from);
    let found = found.or_else(|| env::var_os(name));
    found.filter(|value| !value.is_empty())
}

/// Whether `command`, a name or a path, is a program that can start with the
/// PATH `path`, or else that of Runtime.
pub fn has_command(command: &str, path: Option<&str>) -> bool {
    find_command(command, path).is_some()
}

pub fn find_command(command: &str, path: Option<&str>) -> Option<PathBuf> {
    let path = path.map(OsString::from).or_else(|| env::var_os("PATH"));
    process::find(command, path.as_deref())
}

impl Operations for Programs {
    fn start<'a>(
        &'a self,
        command: Command,
        of: Subject<'a>,
        program: Program,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let begin = self.records.begin(command, of, answer);
            let Begin { answer, new } = begin.await?;
            if let Some(id) = new {
                self.run(id, program).await;
            }
            Ok(answer)
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Operation> {
        Box::pin(async move {
            // Before the record: when it ends in between, that has the output.
            let live = self.live(id);
            let mut found = self.records.get(id).await?;
            if let Some(live) = live.filter(|_| found.state == OperationState::Running) {
                found.output = live.terminal.view().output;
                found.takes_input = live.terminal.takes_input();
            }
            Ok(found)
        })
    }

    fn cancel<'a>(
        &'a self,
        command: Command,
        id: &'a str,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let answer = self.records.cancel(command, id, answer).await?;
            let mut running = lock(&self.running);
            if let Some(live) = running.by_id.get(id) {
                live.terminal.stop();
            } else {
                running.cancelled.insert(id.to_owned());
            }
            drop(running);
            Ok(answer)
        })
    }

    fn input<'a>(&'a self, id: &'a str, line: &'a str) -> Answer<'a, ()> {
        Box::pin(async move {
            let Some(Live { terminal, input }) = self.live(id) else {
                self.records.get(id).await?;
                return Err(Refusal::Conflict(NO_INPUT));
            };
            let given = if input == Input::Secret {
                terminal.secret(line).await
            } else {
                if line.trim().chars().count() >= HIDDEN {
                    terminal.hide([line]);
                }
                terminal.input(line).await
            };
            // It ended, or closed its input.
            given.map_err(|_| Refusal::Conflict(NO_INPUT))
        })
    }

    fn is_signed_in<'a>(
        &'a self,
        program: Program,
        signed_out: Option<&'static str>,
    ) -> Answer<'a, bool> {
        Box::pin(async move {
            let found = self.ask(program, signed_out).await;
            found.map_err(broken)
        })
    }

    fn mark<'a>(&'a self, account: &'a str) -> Answer<'a, ()> {
        Box::pin(async move { self.accounts.mark(account).await.map_err(broken) })
    }

    fn unmark<'a>(&'a self, account: &'a str) -> Answer<'a, ()> {
        Box::pin(async move { self.accounts.unmark(account).await.map_err(broken) })
    }

    fn forget<'a>(&'a self, account: &'a str) -> Answer<'a, ()> {
        Box::pin(async move { self.accounts.forget(account).await.map_err(broken) })
    }
}

fn broken(cause: anyhow::Error) -> Refusal {
    Refusal::Failed(cause.into())
}
