//! The Executions with their attempts. Every change locks the row of the
//! Execution first, so two changes come one after the other.

mod rows;
#[cfg(test)]
mod tests;

use super::{Change, Database, StoreError, commands::in_change, failed, projects, random};
use crate::domain::{
    Answer, Attempt, Execution, ExecutionState, Executions, Kept, Pinned, ReadGraph, Refusal, Span,
    Step, StepState,
};
use chrono::{DateTime, SubsecRound as _, Utc};
use rows::{AttemptRow, Row};

const GET: &str = "SELECT id, project_id, workflow_id, workflow_version, graph, revision, state, \
    ending, ending_reason, created_at, started_at, ended_at FROM executions WHERE id = $1";
const ATTEMPTS: &str = "SELECT number, step, visit, attempt, state, outcome, follows, stopping, \
    stuck, started_at, ended_at FROM attempts WHERE execution_id = $1 ORDER BY number";

/// The time that something begins or ends with its change to `state`.
const fn at(mut span: Span, is_begun: bool, is_over: bool, now: DateTime<Utc>) -> Span {
    if is_begun && span.started_at.is_none() {
        span.started_at = Some(now);
    }
    if is_over && span.ended_at.is_none() {
        span.ended_at = Some(now);
    }
    span
}

fn attempt_span(span: Span, state: StepState, now: DateTime<Utc>) -> Span {
    at(span, state == StepState::Running, state.is_over(), now)
}

const fn span(span: Span, state: ExecutionState, now: DateTime<Utc>) -> Span {
    // One that was cancelled before it began has no beginning.
    let is_begun = matches!(state, ExecutionState::Running | ExecutionState::Waiting);
    at(span, is_begun, state.is_over(), now)
}

async fn add(change: &mut Change, id: &str, with: Pinned<'_>) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO executions (id, project_id, workflow_id, workflow_version, \
        graph, graph_digest, settings, settings_digest, revision, state, created_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 0, 'queued', $9)";
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(id).bind(with.project).bind(with.workflow);
        let add = add.bind(with.version).bind(with.graph).bind(with.graph_digest);
        let add = add.bind(with.settings).bind(with.settings_digest).bind(Utc::now());
        add.execute(connection).await?;
    });
    Ok(())
}

/// Lock the row until the change ends. False when there is none.
async fn lock(change: &mut Change, id: &str) -> Result<bool, StoreError> {
    const LOCK: &str = "UPDATE executions SET revision = revision + 1 WHERE id = $1";
    let locked = in_change!(change, connection => {
        sqlx::query(LOCK).bind(id).execute(connection).await?.rows_affected()
    });
    Ok(locked > 0)
}

async fn load(change: &mut Change, id: &str) -> Result<Kept, Refusal> {
    let (row, attempts): (Option<Row>, Vec<AttemptRow>) = in_change!(change, connection => {
        let row = sqlx::query_as(GET).bind(id).fetch_optional(&mut *connection).await;
        let all = sqlx::query_as(ATTEMPTS).bind(id).fetch_all(connection).await;
        (row.map_err(StoreError::from)?, all.map_err(StoreError::from)?)
    });
    rows::kept(row.ok_or(Refusal::NotFound)?, attempts)
}

async fn save(change: &mut Change, kept: &Kept) -> Result<(), Refusal> {
    const SET: &str = "UPDATE executions SET state = $1, ending = $2, ending_reason = $3, \
        started_at = $4, ended_at = $5 WHERE id = $6";
    let ending = kept.execution.ending.as_ref();
    let (state, why) = (
        ending.map(|ending| ending.state.as_str()),
        ending.and_then(|ending| ending.why.as_deref()),
    );
    in_change!(change, connection => {
        let set = sqlx::query(SET).bind(kept.execution.state.as_str());
        let set = set.bind(state).bind(why);
        let set = set.bind(kept.span.started_at).bind(kept.span.ended_at).bind(&kept.id);
        set.execute(connection).await.map_err(StoreError::from)?;
    });
    Ok(())
}

async fn save_attempt(
    change: &mut Change,
    id: &str,
    one: &Attempt,
    span: Span,
) -> Result<(), Refusal> {
    const SET: &str = "INSERT INTO attempts (execution_id, number, step, visit, attempt, state, \
        outcome, follows, stopping, stuck, started_at, ended_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) \
        ON CONFLICT (execution_id, number) DO UPDATE SET state = excluded.state, \
        outcome = excluded.outcome, stopping = excluded.stopping, stuck = excluded.stuck, \
        started_at = excluded.started_at, ended_at = excluded.ended_at";
    let outcome = one.outcome.as_ref().map(serde_json::to_string).transpose();
    let outcome = outcome.map_err(|e| failed(e.into()))?;
    in_change!(change, connection => {
        let set = sqlx::query(SET).bind(id).bind(one.number).bind(&one.step);
        let set = set.bind(i64::from(one.visit)).bind(i64::from(one.attempt));
        let set = set.bind(one.state.as_str()).bind(outcome).bind(one.follows);
        let set = set.bind(one.stopping).bind(one.stuck);
        let set = set.bind(span.started_at).bind(span.ended_at);
        set.execute(connection).await.map_err(StoreError::from)?;
    });
    Ok(())
}

/// Keep `next` in place of what `kept` has: only what changed is written.
async fn replace(change: &mut Change, kept: &mut Kept, next: Execution) -> Result<(), Refusal> {
    // As exact as both databases keep it: the answer is what a later read says.
    let now = Utc::now().trunc_subsecs(6);
    for (index, one) in next.attempts.iter().enumerate() {
        if kept.execution.attempts.get(index) == Some(one) {
            continue;
        }
        let before = kept.spans.get(index).copied().unwrap_or_default();
        let span = attempt_span(before, one.state, now);
        save_attempt(change, &kept.id, one, span).await?;
        match kept.spans.get_mut(index) {
            Some(known) => *known = span,
            None => kept.spans.push(span),
        }
    }
    kept.span = span(kept.span, next.state, now);
    kept.execution = next;
    save(change, kept).await
}

impl Executions for Database {
    fn start<'a>(&'a self, with: Pinned<'a>, read: ReadGraph<'a>) -> Answer<'a, String> {
        Box::pin(async move {
            let first = Execution::start(&read(with.graph)?);
            let first = first.map_err(|e| Refusal::Failed(format!("no start: {e:?}").into()))?;
            let id = random::ulid(Utc::now()).map_err(failed)?;
            let mut change = self.change().await?;
            // The project cannot be deleted meanwhile.
            let project = projects::lock(&mut change, with.project).await?;
            project.ok_or(Refusal::NotFound)?;
            add(&mut change, &id, with).await?;
            let mut kept = load(&mut change, &id).await?;
            Box::pin(replace(&mut change, &mut kept, first)).await?;
            change.commit().await?;
            Ok(id)
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Kept> {
        Box::pin(async move { load(&mut self.look().await?, id).await })
    }

    fn change<'a>(&'a self, id: &'a str, read: ReadGraph<'a>, step: Step<'a>) -> Answer<'a, Kept> {
        Box::pin(async move {
            let mut change = Self::change(self).await?;
            if !lock(&mut change, id).await? {
                return Err(Refusal::NotFound);
            }
            let mut kept = load(&mut change, id).await?;
            let mut next = kept.execution.clone();
            step(&read(&kept.graph)?, &mut next)?;
            Box::pin(replace(&mut change, &mut kept, next)).await?;
            change.commit().await?;
            Ok(kept)
        })
    }
}
