use super::{
    super::agents::{ACCOUNT_BUSY, BUSY},
    *,
};
use crate::{
    domain::{Accounts, AgentDrivers, DriverSettings, NewAccount},
    store::database::tests::Place,
};

fn command(operation: &'static str, key: &str) -> Command {
    Command {
        operation,
        key: key.into(),
        digest: [0; 32],
    }
}

fn id(one: Operation) -> Result<String, Refusal> {
    Ok(one.id)
}

async fn driver(db: &Database, name: &str) -> String {
    let settings = DriverSettings {
        kind: "codex",
        json: "{}",
    };
    let command = command("createAgentDriver", name);
    let made = AgentDrivers::create(db, command, name, settings, &|made| Ok(made.id));
    made.await.unwrap()
}

async fn begin(db: &Database, key: &str, subject: &str) -> Result<Begin, Refusal> {
    begin_a(db, key, OperationKind::Install, subject).await
}

async fn begin_a(
    db: &Database,
    key: &str,
    kind: OperationKind,
    id: &str,
) -> Result<Begin, Refusal> {
    let command = command("start", key);
    let of = Subject { kind, id };
    let id = &self::id;
    OperationRecords::begin(db, command, of, id).await
}

async fn get(db: &Database, id: &str) -> Operation {
    OperationRecords::get(db, id).await.unwrap()
}

fn is_conflict<T>(result: &Result<T, Refusal>, why: &str) -> bool {
    matches!(result, Err(Refusal::Conflict(found)) if *found == why)
}

fn done(output: &str) -> Outcome {
    Outcome {
        state: OperationState::Succeeded,
        output: output.into(),
        reason: None,
    }
}

async fn one_runs_at_a_time_for_a_driver(db: &Database) {
    let (one, other) = (&driver(db, "one").await, &driver(db, "other").await);
    let two = tokio::join!(begin(db, "a", one), begin(db, "b", one));
    let (first, key, late) = match two {
        (Ok(first), late) => (first, "a", late),
        (late, Ok(first)) => (first, "b", late),
        both => unreachable!("{both:?}"),
    };
    assert!(is_conflict(&late, RUNS), "{late:?}");
    assert_eq!(first.new.as_ref(), Some(&first.answer));
    // The same command again starts nothing.
    let again = begin(db, key, one).await.unwrap();
    assert_eq!((again.answer, again.new), (first.answer.clone(), None));
    assert!(begin(db, "c", other).await.unwrap().new.is_some());

    let end = db.end(&first.answer, done("fine")).await;
    end.unwrap();
    assert!(begin(db, "d", one).await.unwrap().new.is_some());
    let nobody = begin(db, "e", "00").await;
    assert!(matches!(nobody, Err(Refusal::NotFound)));
}

async fn an_end_stays(db: &Database) {
    let subject = &driver(db, "end").await;
    let id = &begin(db, "end", subject).await.unwrap().answer;
    let runs = get(db, id).await;
    assert_eq!((runs.state, runs.ended_at), (OperationState::Running, None));
    let cancel =
        |key| OperationRecords::cancel(db, command("cancelOperation", key), id, &super::tests::id);
    assert_eq!(&cancel("k").await.unwrap(), id);
    let reason = Some(Reason {
        code: "timed_out".into(),
        message: "timed out".into(),
    });
    let failed = Outcome {
        state: OperationState::Failed,
        output: "é".into(),
        reason: reason.clone(),
    };
    db.end(id, failed).await.unwrap();
    db.end(id, done("late")).await.unwrap();
    let ended = get(db, id).await;
    assert_eq!(
        (ended.state, ended.reason),
        (OperationState::Failed, reason)
    );
    assert_eq!(ended.output, "é");
    assert!(ended.ended_at.is_some());
    assert!(is_conflict(&cancel("l").await, ENDED));
    // It was done before the end.
    assert_eq!(&cancel("k").await.unwrap(), id);
}

async fn a_driver_stays_while_something_runs_for_it(db: &Database) {
    let subject = &driver(db, "busy").await;
    let id = begin(db, "busy", subject).await.unwrap().answer;
    let refused = AgentDrivers::delete(db, subject, 1).await;
    assert!(is_conflict(&refused, BUSY), "{refused:?}");
    db.end(&id, done("")).await.unwrap();
    AgentDrivers::delete(db, subject, 1).await.unwrap();
    assert_eq!(get(db, &id).await.state, OperationState::Succeeded);
}

async fn a_start_ends_what_was_cut_off(db: &Database) {
    let reason = || Reason {
        code: "interrupted".into(),
        message: "stopped".into(),
    };
    db.end_all(reason()).await.unwrap();
    let subject = &driver(db, "left").await;
    let id = begin(db, "left", subject).await.unwrap().answer;
    assert_eq!(db.end_all(reason()).await.unwrap(), 1);
    let left = get(db, &id).await;
    let expected = (OperationState::Failed, Some(reason()));
    assert_eq!((left.state, left.reason), expected);
    assert_eq!(db.end_all(reason()).await.unwrap(), 0);
}

async fn account(db: &Database) -> String {
    let new = NewAccount {
        driver: &driver(db, "signs").await,
        name: "Work",
        method: "browser",
        projects: &[],
    };
    let made = |made: crate::domain::Account| Ok(made.id);
    let made = Accounts::create(db, command("createAccount", "work"), new, &made).await;
    made.unwrap()
}

/// What the last operation said counts, and one that runs says nothing yet.
async fn an_account_is_as_its_last_operation_left_it(db: &Database) {
    let account = &account(db).await;
    let signed_in = async || Accounts::get(db, account).await.unwrap().signed_in;
    assert_eq!(signed_in().await, None);
    let failed = || Outcome {
        state: OperationState::Failed,
        ..done("")
    };
    for (key, kind, outcome, left) in [
        ("in", OperationKind::SignIn, done(""), Some(true)),
        ("out", OperationKind::SignOut, done(""), Some(false)),
        ("again", OperationKind::SignIn, done(""), Some(true)),
        ("failed", OperationKind::SignIn, failed(), None),
    ] {
        let before = signed_in().await;
        let id = begin_a(db, key, kind, account).await.unwrap().answer;
        assert_eq!(signed_in().await, before, "{key}");
        let busy = Accounts::delete(db, account, 1).await;
        assert!(is_conflict(&busy, ACCOUNT_BUSY), "{busy:?}");
        db.end(&id, outcome).await.unwrap();
        assert_eq!(signed_in().await, left, "{key}");
        let all = Accounts::list(db, None, 10).await.unwrap();
        assert_eq!(all[0].signed_in, left, "{key}");
    }
    Accounts::delete(db, account, 1).await.unwrap();
    let gone = begin_a(db, "gone", OperationKind::SignIn, account).await;
    assert!(matches!(gone, Err(Refusal::NotFound)));
}

async fn keeps_operations(place: Place) {
    let db = Box::pin(place.open(&[])).await.unwrap();
    one_runs_at_a_time_for_a_driver(&db).await;
    an_end_stays(&db).await;
    a_driver_stays_while_something_runs_for_it(&db).await;
    a_start_ends_what_was_cut_off(&db).await;
    an_account_is_as_its_last_operation_left_it(&db).await;
    db.close().await;
}

#[tokio::test]
async fn sqlite_keeps_operations() {
    Box::pin(keeps_operations(Place::sqlite())).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_operations() {
    Box::pin(keeps_operations(Place::postgres("operations").await)).await;
}
