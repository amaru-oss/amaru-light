//! The answers of commands that change nothing in the store.

use super::{Begun, Database};
use crate::domain::{Answer, Command, KeepsAnswers};

impl KeepsAnswers for Database {
    fn find(&self, command: Command) -> Answer<'_, Option<String>> {
        Box::pin(async move {
            Ok(match self.begin(command).await? {
                Begun::Again(answer) => Some(answer),
                // Dropped, so it is as if it never began.
                Begun::First(_) => None,
            })
        })
    }

    fn keep(&self, command: Command, answer: String) -> Answer<'_, String> {
        Box::pin(async move {
            match self.begin(command).await? {
                Begun::Again(answer) => Ok(answer),
                Begun::First(work) => work.finish(answer).await,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::Refusal, store::database::tests::Place};

    fn command(digest: u8) -> Command {
        Command {
            operation: "checkProjectAccess",
            key: "k".to_owned(),
            digest: [digest; 32],
        }
    }

    async fn keeps_the_first_answer(place: Place) {
        let database = place.open(&[]).await.unwrap();
        // To look leaves nothing behind.
        for _ in 0..2 {
            assert_eq!(database.find(command(0)).await.unwrap(), None);
        }
        for given in ["first", "second"] {
            let kept = database.keep(command(0), given.to_owned()).await;
            assert_eq!(kept.unwrap(), "first");
        }
        let found = database.find(command(0)).await.unwrap();
        assert_eq!(found.as_deref(), Some("first"));
        let other = database.find(command(1)).await;
        assert!(matches!(other, Err(Refusal::KeyReused)));
        database.close().await;
    }

    #[tokio::test]
    async fn sqlite_keeps_the_first_answer() {
        keeps_the_first_answer(Place::sqlite()).await;
    }

    #[tokio::test]
    #[ignore = "needs PostgreSQL: make test-postgres"]
    async fn postgres_keeps_the_first_answer() {
        keeps_the_first_answer(Place::postgres("answers").await).await;
    }
}
