//! What the API cannot show: the stop of Runtime, and what a program gets.

use super::*;
use crate::{
    domain::{AgentDrivers, DriverSettings, OperationKind},
    store::{Database, StateFolder},
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Records whose first end cannot be stored.
struct Fails {
    database: Database,
    failed: AtomicBool,
}

impl OperationRecords for Fails {
    fn begin<'a>(
        &'a self,
        command: Command,
        of: Subject<'a>,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, Begin> {
        OperationRecords::begin(&self.database, command, of, answer)
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Operation> {
        OperationRecords::get(&self.database, id)
    }

    fn cancel<'a>(
        &'a self,
        command: Command,
        id: &'a str,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, String> {
        self.database.cancel(command, id, answer)
    }

    fn end<'a>(&'a self, id: &'a str, outcome: Outcome) -> Answer<'a, ()> {
        if self.failed.swap(true, Ordering::Relaxed) {
            return self.database.end(id, outcome);
        }
        Box::pin(async { Err(crate::domain::Refusal::Failed("no database".into())) })
    }

    fn end_all(&self, reason: Reason) -> Answer<'_, u64> {
        self.database.end_all(reason)
    }
}

struct Started {
    _home: tempfile::TempDir,
    _folder: StateFolder,
    database: Database,
    programs: Programs,
    driver: String,
}

fn command(key: &str) -> Command {
    Command {
        operation: "test",
        key: key.into(),
        digest: [0; 32],
    }
}

async fn started() -> Started {
    let home = tempfile::tempdir().unwrap();
    let folder = StateFolder::open(&home.path().join("state")).unwrap();
    let database = Database::sqlite(&folder).await.unwrap();
    let settings = DriverSettings {
        kind: "codex",
        json: "{}",
    };
    let made = |made: crate::domain::AgentDriver| Ok(made.id);
    let driver = AgentDrivers::create(&database, command("d"), "codex", settings, &made).await;
    let find: FindSecret = Arc::new(|_| Box::pin(async { Ok(None) }));
    let report = |of: &str, why: &str| unreachable!("{of}: {why}");
    Started {
        programs: Programs::new(
            Arc::new(database.clone()),
            Folders::new(home.path().join("accounts")),
            find,
            Arc::new(report),
        ),
        driver: driver.unwrap(),
        _home: home,
        _folder: folder,
        database,
    }
}

impl Started {
    async fn ended(&self, id: &str) -> Operation {
        let ended = async {
            loop {
                let now = self.programs.get(id).await.unwrap();
                if now.state != OperationState::Running {
                    return now;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let ended = tokio::time::timeout(Duration::from_secs(10), ended).await;
        ended.expect("it still runs")
    }

    async fn run(&self, script: &str) -> String {
        self.run_with(script, BTreeMap::new()).await
    }

    async fn run_with(&self, script: &str, variables: BTreeMap<String, Variable>) -> String {
        let program = Program {
            line: ["sh", "-c", script].map(ToOwned::to_owned).to_vec(),
            variables,
            input: Input::Nothing,
            folder: None,
            proof: None,
        };
        let id = |one: Operation| Ok(one.id);
        let of = Subject {
            kind: OperationKind::Install,
            id: &self.driver,
        };
        let started = self.programs.start(command(script), of, program, &id);
        started.await.unwrap()
    }
}

/// Otherwise nothing could run for the driver until the next start.
#[tokio::test]
async fn an_end_that_cannot_be_stored_is_stored_later() {
    for (script, state) in [
        (Some("echo done"), OperationState::Succeeded),
        (None, OperationState::Failed),
    ] {
        let mut started = started().await;
        let records = Fails {
            database: started.database.clone(),
            failed: AtomicBool::new(false),
        };
        let reports = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&reports);
        let report = move |of: &str, _: &str| lock(&seen).push(of.to_owned());
        let secret = Arc::clone(&started.programs.secret);
        started.programs = Programs::new(
            Arc::new(records),
            Folders::new(PathBuf::new()),
            secret,
            Arc::new(report),
        );
        // The variable without its secret keeps the second one from starting.
        let missing = SecretName::new("GONE").map(Variable::Secret);
        let missing = missing.filter(|_| script.is_none());
        let variables = missing.map(|gone| ("X".to_owned(), gone));
        let id = started
            .run_with(script.unwrap_or("exit 0"), variables.into_iter().collect())
            .await;
        let end = started.ended(&id).await;
        assert_eq!(end.state, state);
        assert_eq!(*lock(&reports), ["endOperation"]);
        started.run("exit 0").await;
    }
}

/// While a secret is read, for example.
#[tokio::test]
async fn a_cancellation_before_the_program_is_there_counts() {
    let mut started = started().await;
    let (reads, go) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (says, waits) = (Arc::clone(&reads), Arc::clone(&go));
    started.programs.secret = Arc::new(move |_| {
        let (says, waits) = (Arc::clone(&says), Arc::clone(&waits));
        Box::pin(async move {
            says.notify_one();
            waits.notified().await;
            Ok(SecretValue::new("hunter2".to_owned()))
        })
    });
    let secret = Variable::Secret(SecretName::new("TOKEN").unwrap());
    let variables = BTreeMap::from([("X".to_owned(), secret)]);
    let begun = started.run_with("sleep 60", variables);
    let cancel = async {
        reads.notified().await;
        // The same command again has the id already.
        let id = &started.run("sleep 60").await;
        let answer = |one: Operation| Ok(one.id);
        let cancelled = started.programs.cancel(command("cancel"), id, &answer);
        cancelled.await.unwrap();
        go.notify_one();
    };
    let (id, ()) = tokio::join!(begun, cancel);
    assert_eq!(started.ended(&id).await.state, OperationState::Cancelled);
}

/// Below the home directory that the program has, unless the machine that runs
/// this test sets another one.
#[tokio::test]
async fn npm_gets_a_folder_that_needs_no_administrator() {
    let started = started().await;
    let home = Variable::Plain("/home/me".to_owned());
    let home = BTreeMap::from([("HOME".to_owned(), home)]);
    let id = started.run_with("echo \"$NPM_CONFIG_PREFIX\"", home).await;
    let end = started.ended(&id).await;
    let set = |name| env::var(name).ok().filter(|value| !value.is_empty());
    let expected = match (set("NPM_CONFIG_PREFIX"), set("npm_config_prefix")) {
        (Some(prefix), _) => prefix,
        (None, Some(_)) => String::new(),
        (None, None) => "/home/me/.local".to_owned(),
    };
    assert_eq!(end.output, format!("{expected}\n"));
}

/// The end is stored when the stop returns, as the database closes next.
#[tokio::test]
async fn the_stop_ends_what_runs_and_stores_it() {
    let started = started().await;
    let id = started.run("echo begun; sleep 60").await;
    while started.programs.get(&id).await.unwrap().output.is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    started.programs.stop().await;
    let end = OperationRecords::get(&started.database, &id).await.unwrap();
    assert_eq!(
        (end.state, end.reason),
        (OperationState::Failed, Some(cut_off()))
    );
    assert_eq!(end.output, "begun\n");
}

/// A refused request to delete the same account can take the mark away before.
#[tokio::test]
async fn a_folder_that_stays_has_a_mark() {
    let home = tempfile::tempdir().unwrap();
    let folders = Folders::new(home.path().to_owned());
    std::fs::write(home.path().join("a"), "not deleted like a folder").unwrap();
    folders.forget("a").await.unwrap_err();
    assert!(home.path().join("a.deleted").exists());
}
