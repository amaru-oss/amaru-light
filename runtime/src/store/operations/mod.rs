//! The records of operations: what ran on this machine, and how it went.

use super::{
    Begun, Change, Database, StoreError, agents, commands::in_change, database::with_pool, failed,
    random,
};
use crate::domain::{
    Answer, Begin, Command, Operation, OperationKind, OperationRecords, OperationState, Outcome,
    Reason, Refusal, Render, Subject,
};
use chrono::{DateTime, Utc};

#[cfg(test)]
mod tests;

const RUNS: &str = "another operation runs for this: wait for its end, or cancel it";
const ENDED: &str = "this operation has ended";

type Row = (
    String,
    String,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    String,
    Option<String>,
    Option<String>,
);

const GET: &str = "SELECT id, kind, state, started_at, ended_at, output, error_code, \
    error_message FROM operations WHERE id = $1";

const fn kind_word(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Install => "driver_install",
        OperationKind::Uninstall => "driver_uninstall",
        OperationKind::SignIn => "account_sign_in",
        OperationKind::SignOut => "account_sign_out",
    }
}

const fn state_word(state: OperationState) -> &'static str {
    match state {
        OperationState::Running => "running",
        OperationState::Succeeded => "succeeded",
        OperationState::Failed => "failed",
        OperationState::Cancelled => "cancelled",
    }
}

fn unknown(word: &str) -> Refusal {
    Refusal::Failed(format!("the database has an operation that is {word:?}").into())
}

fn kind_of(word: &str) -> Result<OperationKind, Refusal> {
    let all = [
        OperationKind::Install,
        OperationKind::Uninstall,
        OperationKind::SignIn,
        OperationKind::SignOut,
    ];
    let found = all.into_iter().find(|kind| kind_word(*kind) == word);
    found.ok_or_else(|| unknown(word))
}

fn state_of(word: &str) -> Result<OperationState, Refusal> {
    let all = [
        OperationState::Running,
        OperationState::Succeeded,
        OperationState::Failed,
        OperationState::Cancelled,
    ];
    let found = all.into_iter().find(|state| state_word(*state) == word);
    found.ok_or_else(|| unknown(word))
}

fn operation(
    (id, kind, state, started_at, ended_at, output, code, message): Row,
) -> Result<Operation, Refusal> {
    Ok(Operation {
        id,
        kind: kind_of(&kind)?,
        state: state_of(&state)?,
        started_at,
        ended_at,
        output,
        reason: code
            .zip(message)
            .map(|(code, message)| Reason { code, message }),
        takes_input: false,
    })
}

/// Lock the record that an operation is for; false when it is not there.
async fn lock_subject(change: &mut Change, of: Subject<'_>) -> Result<bool, StoreError> {
    match of.kind {
        OperationKind::Install | OperationKind::Uninstall => {
            agents::lock_driver(change, of.id).await
        }
        OperationKind::SignIn | OperationKind::SignOut => {
            Ok(agents::lock_account(change, of.id).await?.is_some())
        }
    }
}

/// Add an operation that runs; false when another one runs for `subject`.
async fn add(change: &mut Change, one: &Operation, subject: &str) -> Result<bool, StoreError> {
    const ADD: &str = "INSERT INTO operations (id, kind, subject, state, started_at, output) \
        VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING";
    let added = in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&one.id).bind(kind_word(one.kind)).bind(subject);
        let add = add.bind(state_word(one.state)).bind(one.started_at).bind(&one.output);
        add.execute(connection).await?.rows_affected()
    });
    Ok(added > 0)
}

/// Lock an operation until the change ends, and read it.
async fn lock(change: &mut Change, id: &str) -> Result<Operation, Refusal> {
    const LOCK: &str = "UPDATE operations SET state = state WHERE id = $1";
    let row: Option<Row> = in_change!(change, connection => {
        let lock = sqlx::query(LOCK).bind(id).execute(&mut *connection).await;
        lock.map_err(StoreError::from)?;
        let get = sqlx::query_as(GET).bind(id).fetch_optional(connection).await;
        get.map_err(StoreError::from)?
    });
    operation(row.ok_or(Refusal::NotFound)?)
}

impl OperationRecords for Database {
    fn begin<'a>(
        &'a self,
        command: Command,
        of: Subject<'a>,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, Begin> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(Begin { answer, new: None }),
                Begun::First(work) => work,
            };
            // So that nobody deletes it before the operation is there.
            if !lock_subject(work.change(), of).await? {
                return Err(Refusal::NotFound);
            }
            let now = Utc::now();
            let one = Operation {
                id: random::ulid(now).map_err(failed)?,
                kind: of.kind,
                state: OperationState::Running,
                started_at: now,
                ended_at: None,
                output: String::new(),
                reason: None,
                takes_input: false,
            };
            if !add(work.change(), &one, of.id).await? {
                return Err(Refusal::Conflict(RUNS));
            }
            let new = Some(one.id.clone());
            let answer = work.finish(answer(one)?).await?;
            Ok(Begin { answer, new })
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Operation> {
        Box::pin(async move {
            let row: Option<Row> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
                get.map_err(StoreError::from)?
            });
            operation(row.ok_or(Refusal::NotFound)?)
        })
    }

    fn cancel<'a>(
        &'a self,
        command: Command,
        id: &'a str,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let found = lock(work.change(), id).await?;
            if found.state != OperationState::Running {
                return Err(Refusal::Conflict(ENDED));
            }
            work.finish(answer(found)?).await
        })
    }

    fn end<'a>(&'a self, id: &'a str, outcome: Outcome) -> Answer<'a, ()> {
        const END: &str = "UPDATE operations SET state = $1, output = $2, error_code = $3, \
            error_message = $4, ended_at = $5 WHERE id = $6 AND state = 'running'";
        Box::pin(async move {
            let (code, message) = outcome.reason.map(|r| (r.code, r.message)).unzip();
            with_pool!(self, write, pool => {
                let end = sqlx::query(END).bind(state_word(outcome.state)).bind(outcome.output);
                let end = end.bind(code).bind(message).bind(Utc::now()).bind(id);
                end.execute(pool).await.map_err(StoreError::from)?;
            });
            Ok(())
        })
    }

    fn end_all(&self, reason: Reason) -> Answer<'_, u64> {
        const END: &str = "UPDATE operations SET state = 'failed', error_code = $1, \
            error_message = $2, ended_at = $3 WHERE state = 'running'";
        Box::pin(async move {
            Ok(with_pool!(self, write, pool => {
                let end = sqlx::query(END).bind(reason.code).bind(reason.message).bind(Utc::now());
                end.execute(pool).await.map_err(StoreError::from)?.rows_affected()
            }))
        })
    }
}
