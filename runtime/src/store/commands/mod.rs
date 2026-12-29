//! Commands that a caller can send again: each is done once, also when two
//! arrive together or Runtime starts again in between.

use super::{Database, StoreError};
use crate::domain::{Command, Refusal};
use chrono::Utc;
use sqlx::{Postgres, Sqlite, Transaction};

/// A transaction in either database. Dropping it undoes it.
#[derive(Debug)]
pub enum Change {
    Sqlite(Transaction<'static, Sqlite>),
    Postgres(Transaction<'static, Postgres>),
}

/// Do the same in the transaction of either database.
macro_rules! in_change {
    ($change:expr, $connection:ident => $body:expr) => {
        match $change {
            Change::Sqlite(transaction) => {
                let $connection = &mut **transaction;
                $body
            }
            Change::Postgres(transaction) => {
                let $connection = &mut **transaction;
                $body
            }
        }
    };
}

pub(super) use in_change;

/// Refuse for the reason `why` when `count` finds rows that name the record
/// `id`, which is locked.
pub(super) async fn unused(
    change: &mut Change,
    id: &str,
    count: &'static str,
    why: &'static str,
) -> Result<(), Refusal> {
    let found: i64 = in_change!(change, connection => {
        let count = sqlx::query_scalar(count).bind(id).fetch_one(connection).await;
        count.map_err(StoreError::from)?
    });
    if found > 0 {
        return Err(Refusal::Conflict(why));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// What there is to do for a command.
#[derive(Debug)]
pub enum Begun {
    First(Work),
    /// It was done before, with this answer.
    Again(String),
}

/// A command that is being done. Its changes and its answer are stored
/// together by `finish`, or not at all.
#[derive(Debug)]
pub struct Work {
    change: Change,
    command: Command,
}

impl From<StoreError> for Refusal {
    fn from(error: StoreError) -> Self {
        Self::Failed(Box::new(error))
    }
}

impl Database {
    /// Begin `command`. When another request with the same key is being done,
    /// this waits for its end.
    ///
    /// Until `finish`, make every change through `Work::change`. Another write
    /// waits for this one in SQLite, which has one writer, and in PostgreSQL it
    /// stays when the command is undone.
    pub async fn begin(&self, command: Command) -> Result<Begun, Refusal> {
        // Boxed, or every caller gets a large future.
        let mut change = Box::pin(self.change()).await?;
        if claim(&mut change, &command).await? {
            return Ok(Begun::First(Work { change, command }));
        }
        let (digest, answer) = done(&mut change, &command).await?;
        if digest != command.digest {
            return Err(Refusal::KeyReused);
        }
        let answer = answer.ok_or_else(|| Refusal::Failed("a command without an answer".into()))?;
        Ok(Begun::Again(answer))
    }

    /// Begin a transaction that only reads. All it reads is of one moment.
    pub(super) async fn look(&self) -> Result<Change, StoreError> {
        const ONE_MOMENT: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY";
        Ok(match self {
            Self::Sqlite { read, .. } => Change::Sqlite(read.begin().await?),
            Self::Postgres(pool) => Change::Postgres(pool.begin_with(ONE_MOMENT).await?),
        })
    }

    /// Begin a transaction for a change that is no command.
    pub(super) async fn change(&self) -> Result<Change, StoreError> {
        Ok(match self {
            Self::Sqlite { write, .. } => Change::Sqlite(write.begin().await?),
            Self::Postgres(pool) => Change::Postgres(pool.begin().await?),
        })
    }
}

impl Work {
    /// Where the command makes its changes.
    pub const fn change(&mut self) -> &mut Change {
        &mut self.change
    }

    /// Keep the changes, and the answer for when the command comes again.
    pub async fn finish(mut self, answer: String) -> Result<String, Refusal> {
        const ANSWER: &str = "UPDATE commands SET answer = $1 WHERE operation = $2 AND key = $3";
        in_change!(&mut self.change, connection => {
            let set = sqlx::query(ANSWER).bind(&answer).bind(self.command.operation);
            set.bind(&self.command.key).execute(connection).await.map(drop)
        })
        .map_err(StoreError::from)?;
        self.change.commit().await?;
        Ok(answer)
    }
}

impl Change {
    pub(super) async fn commit(self) -> Result<(), StoreError> {
        match self {
            Self::Sqlite(transaction) => transaction.commit().await?,
            Self::Postgres(transaction) => transaction.commit().await?,
        }
        Ok(())
    }
}

/// Whether nobody did `command` before. PostgreSQL makes a second transaction
/// wait here for the first; SQLite has one writer.
async fn claim(change: &mut Change, command: &Command) -> Result<bool, StoreError> {
    const CLAIM: &str = "INSERT INTO commands (operation, key, digest, created_at) \
        VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING";
    let added = in_change!(change, connection => {
        let claim = sqlx::query(CLAIM).bind(command.operation).bind(&command.key);
        let claim = claim.bind(command.digest.as_slice()).bind(Utc::now());
        claim.execute(connection).await?.rows_affected()
    });
    Ok(added > 0)
}

/// The digest and the answer of the command that has the key of `command`.
async fn done(
    change: &mut Change,
    command: &Command,
) -> Result<(Vec<u8>, Option<String>), StoreError> {
    const DONE: &str = "SELECT digest, answer FROM commands WHERE operation = $1 AND key = $2";
    let done = in_change!(change, connection => {
        let done = sqlx::query_as(DONE).bind(command.operation).bind(&command.key);
        done.fetch_one(connection).await
    });
    Ok(done?)
}
