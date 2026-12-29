//! How the first setup ended.

use super::{Begun, Change, Database, StoreError, commands::in_change, database::with_pool};
use crate::domain::{Answer, Command, KeepsSetup, Refusal, Render, Setup, SetupOutcome};
use chrono::{DateTime, Utc};

const STATE: &str = "SELECT (SELECT COUNT(*) FROM projects), \
    (SELECT outcome FROM setup), (SELECT completed_at FROM setup)";

type Row = (i64, Option<String>, Option<DateTime<Utc>>);

fn read((projects, outcome, at): Row) -> Result<Setup, Refusal> {
    let outcome = match outcome.as_deref() {
        None => None,
        Some("finished") => Some(SetupOutcome::Finished),
        Some("skipped") => Some(SetupOutcome::Skipped),
        Some(other) => {
            let why = format!("the database has a setup that ended with {other:?}");
            return Err(Refusal::Failed(why.into()));
        }
    };
    Ok(Setup {
        completed: at.zip(outcome),
        has_projects: projects > 0,
    })
}

const fn name(outcome: SetupOutcome) -> &'static str {
    match outcome {
        SetupOutcome::Finished => "finished",
        SetupOutcome::Skipped => "skipped",
    }
}

/// The first outcome stays.
async fn end(change: &mut Change, outcome: SetupOutcome) -> Result<Row, StoreError> {
    const END: &str = "INSERT INTO setup (id, outcome, completed_at) VALUES (1, $1, $2) \
        ON CONFLICT DO NOTHING";
    Ok(in_change!(change, connection => {
        let end = sqlx::query(END).bind(name(outcome)).bind(Utc::now());
        end.execute(&mut *connection).await?;
        sqlx::query_as(STATE).fetch_one(connection).await?
    }))
}

impl KeepsSetup for Database {
    fn state(&self) -> Answer<'_, Setup> {
        Box::pin(async move {
            read(with_pool!(self, read, pool => {
                sqlx::query_as(STATE).fetch_one(pool).await.map_err(StoreError::from)?
            }))
        })
    }

    fn complete<'a>(
        &'a self,
        command: Command,
        outcome: SetupOutcome,
        answer: Render<'a, Setup>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let now = read(end(work.change(), outcome).await?)?;
            work.finish(answer(now)?).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::database::tests::Place;

    fn command(key: &str) -> Command {
        Command {
            operation: "completeSetup",
            key: key.to_owned(),
            digest: [0; 32],
        }
    }

    async fn keeps_the_first_end(place: Place) {
        let database = place.open(&[]).await.unwrap();
        let before = database.state().await.unwrap();
        assert!(before.is_needed() && before.completed.is_none());
        let answer = |setup: Setup| Ok(format!("{:?}", setup.completed.unwrap().1));
        for (key, outcome) in [
            ("a", SetupOutcome::Skipped),
            ("b", SetupOutcome::Finished),
            ("a", SetupOutcome::Skipped),
        ] {
            let said = database.complete(command(key), outcome, &answer).await;
            assert_eq!(said.unwrap(), "Skipped");
        }
        let after = database.state().await.unwrap();
        assert!(!after.is_needed());
        assert_eq!(after.completed.unwrap().1, SetupOutcome::Skipped);
        database.close().await;
    }

    #[tokio::test]
    async fn sqlite_keeps_the_first_end() {
        keeps_the_first_end(Place::sqlite()).await;
    }

    #[tokio::test]
    #[ignore = "needs PostgreSQL: make test-postgres"]
    async fn postgres_keeps_the_first_end() {
        keeps_the_first_end(Place::postgres("setup").await).await;
    }
}
