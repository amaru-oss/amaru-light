//! What the API cannot show: the stop of Runtime, and what a program gets.

use super::*;
use crate::{
    domain::{AgentDrivers, DriverSettings, OperationKind},
    store::{Database, StateFolder},
};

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
        programs: Programs::new(Arc::new(database.clone()), find, Arc::new(report)),
        driver: driver.unwrap(),
        _home: home,
        _folder: folder,
        database,
    }
}

impl Started {
    async fn run(&self, script: &str) -> String {
        let program = Program {
            line: ["sh", "-c", script].map(ToOwned::to_owned).to_vec(),
            variables: BTreeMap::new(),
            leaves: None,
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

/// The end is stored when the stop returns, as the database closes next.
#[tokio::test]
async fn the_stop_ends_what_runs_and_stores_it() {
    let started = started().await;
    let id = started.run("echo begun; sleep 60").await;
    while started.programs.get(&id).await.unwrap().output.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    started.programs.stop().await;
    let end = OperationRecords::get(&started.database, &id).await.unwrap();
    assert_eq!(
        (end.state, end.reason),
        (OperationState::Failed, Some(cut_off()))
    );
    assert_eq!(end.output, "begun\n");
}
