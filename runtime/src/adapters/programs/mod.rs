//! Runs the programs of operations, and stores how each ended.

use crate::{
    domain::{
        Answer, Begin, Command, Operation, OperationRecords, OperationState, Operations, Outcome,
        Program, Reason, Render, SecretName, SecretValue, Subject, Variable,
    },
    settings::{DATABASE_URL_ENV, KEY_FILE_ENV},
};
use amaru_support::{
    lock, npm, process,
    terminal::{self, End, News, Terminal},
};
use anyhow::{Context, Result, anyhow};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    ffi::OsString,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Notify, task::JoinSet};

#[cfg(test)]
mod tests;

/// How long to wait before an end is stored again that could not be.
const PAUSE: Duration = Duration::from_secs(1);

/// Finds the value of a secret; `None` when there is none with that name.
pub type FindSecret =
    Arc<dyn for<'a> Fn(&'a SecretName) -> Answer<'a, Option<SecretValue>> + Send + Sync>;

/// Gets what went wrong with a record: the operation, and why.
pub type Report = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Default)]
struct Running {
    by_id: HashMap<String, Arc<Terminal>>,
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
    secret: FindSecret,
    report: Report,
    running: Arc<Mutex<Running>>,
}

impl Programs {
    pub fn new(records: Arc<dyn OperationRecords>, secret: FindSecret, report: Report) -> Self {
        Self {
            records,
            secret,
            report,
            running: Arc::default(),
        }
    }

    /// Ask every program to end, also those that start later.
    pub fn halt(&self) {
        let mut running = lock(&self.running);
        running.stopping = true;
        running.by_id.values().for_each(|program| program.stop());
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

    async fn launch(&self, program: &Program, ended: &Arc<Notify>) -> Result<Arc<Terminal>> {
        let (variables, secrets) = self.variables(&program.variables).await?;
        let (command, arguments) = program.line.split_first().context("there is no command")?;
        let mut command = terminal::program(command, arguments, &variables);
        command.stdin(Stdio::null());
        // What Runtime keeps its secrets with is not for others.
        command
            .env_remove(DATABASE_URL_ENV)
            .env_remove(KEY_FILE_ENV);
        // Only npm reads it.
        if let Some(prefix) = npm::prefix(|name| variable(&variables, name)) {
            command.env(npm::PREFIX_VARIABLE, prefix);
        }
        let ended = Arc::clone(ended);
        let tell = move |news| {
            if news == News::Ended {
                ended.notify_one();
            }
        };
        let terminal = Terminal::start(&mut command, None, Some(Box::new(tell)))?;
        terminal.hide(secrets.iter().map(SecretValue::reveal));
        Ok(terminal)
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
        running.by_id.insert(id.clone(), Arc::clone(&terminal));
        if running.stopping || running.cancelled.remove(&id) {
            terminal.stop();
        }
        let programs = self.clone();
        running.ends.spawn(async move {
            ended.notified().await;
            let view = terminal.view();
            let end = view.end.map_or(End::Finished, |(end, _)| end);
            let outcome = programs.outcome(&end, &program);
            programs.end(&id, outcome, view.output).await;
            // Later than the record, so that it is always in one of the two.
            lock(&programs.running).by_id.remove(&id);
        });
    }

    fn outcome(&self, end: &End, program: &Program) -> Ended {
        match end {
            End::Finished => match &program.leaves {
                Some(command) if !leaves(command, &program.variables) => failed(
                    "not_on_path",
                    format!(
                        "it ended well, and there is no {command} on the PATH: add the folder \
                         that it was installed in, or give the agent driver the path as its command"
                    ),
                ),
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

/// Whether `command` can be started with these variables.
fn leaves(command: &str, variables: &BTreeMap<String, Variable>) -> bool {
    let path = match variables.get("PATH") {
        Some(Variable::Plain(path)) => Some(path.as_str()),
        _ => None,
    };
    has_command(command, path)
}

/// Whether `command`, a name or a path, is a program that can start with the
/// PATH `path`, or else that of Runtime.
pub fn has_command(command: &str, path: Option<&str>) -> bool {
    let path = path.map(OsString::from).or_else(|| env::var_os("PATH"));
    process::find(command, path.as_deref()).is_some()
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
            let live = lock(&self.running).by_id.get(id).map(|one| one.view());
            let mut found = self.records.get(id).await?;
            if let Some(view) = live.filter(|_| found.state == OperationState::Running) {
                found.output = view.output;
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
            if let Some(program) = running.by_id.get(id) {
                program.stop();
            } else {
                running.cancelled.insert(id.to_owned());
            }
            drop(running);
            Ok(answer)
        })
    }
}
