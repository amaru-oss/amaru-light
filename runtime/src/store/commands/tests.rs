use super::*;
use crate::store::database::tests::Place;
use sqlx::AssertSqlSafe;
use std::time::Duration;

fn command(key: &str, digest: u8) -> Command {
    Command {
        operation: "createProject",
        key: key.to_owned(),
        digest: [digest; 32],
    }
}

async fn add_row(work: &mut Work) {
    const ADD: &str = "INSERT INTO done (id) VALUES (1)";
    in_change!(work.change(), connection => {
        sqlx::query(ADD).execute(connection).await.map(drop)
    })
    .unwrap();
}

/// Do `command`, which adds a row, and return its answer and whether it was
/// done now.
async fn run(database: &Database, command: Command) -> Result<(String, bool), Refusal> {
    let mut work = match database.begin(command).await? {
        Begun::Again(answer) => return Ok((answer, false)),
        Begun::First(work) => work,
    };
    add_row(&mut work).await;
    // Time for the others to arrive.
    tokio::time::sleep(Duration::from_millis(20)).await;
    let answer = format!("{{\"at\":\"{}\"}}", Utc::now().to_rfc3339());
    Ok((work.finish(answer).await?, true))
}

async fn count(database: &Database, table: &str) -> i64 {
    let count = AssertSqlSafe(format!("SELECT count(*) FROM {table}"));
    match database {
        Database::Sqlite { read, .. } => sqlx::query_scalar(count).fetch_one(read).await,
        Database::Postgres(pool) => sqlx::query_scalar(count).fetch_one(pool).await,
    }
    .unwrap()
}

async fn open(place: &Place) -> Database {
    let table = (100, "CREATE TABLE done (id INTEGER)");
    Box::pin(place.open(&[table])).await.unwrap()
}

/// Work that is given up leaves nothing, and its key is free.
async fn forgets_what_is_given_up(database: &Database) {
    let begun = database.begin(command("k", 1)).await.unwrap();
    let Begun::First(mut work) = begun else {
        unreachable!("nobody did it");
    };
    add_row(&mut work).await;
    drop(work);
    assert_eq!(count(database, "done").await, 0);
}

/// Of many at the same time one is done, and all get its answer.
async fn does_one_of_many(database: &Database) {
    let all = (0..8).map(|_| {
        let database = database.clone();
        tokio::spawn(async move { run(&database, command("k", 1)).await.unwrap() })
    });
    let mut answers = Vec::new();
    for one in all.collect::<Vec<_>>() {
        answers.push(one.await.unwrap());
    }
    assert_eq!(answers.iter().filter(|a| a.1).count(), 1);
    assert!(answers.iter().all(|a| a.0 == answers[0].0), "{answers:?}");
    assert_eq!(count(database, "done").await, 1);
}

/// What both databases have to do.
async fn does_a_command_once(place: Place) {
    let database = open(&place).await;
    forgets_what_is_given_up(&database).await;
    does_one_of_many(&database).await;

    let other = run(&database, command("k", 2)).await;
    assert!(matches!(other, Err(Refusal::KeyReused)), "{other:?}");
    // Another operation has its own keys.
    let mut elsewhere = command("k", 2);
    elsewhere.operation = "createRole";
    assert!(run(&database, elsewhere).await.unwrap().1);
    assert_eq!(count(&database, "commands").await, 2);
    database.close().await;
}

#[tokio::test]
async fn sqlite_does_a_command_once() {
    does_a_command_once(Place::sqlite()).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_does_a_command_once() {
    does_a_command_once(Place::postgres("commands").await).await;
}
