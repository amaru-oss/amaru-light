//! The Executions with their attempts. Every change locks the row of the
//! Execution first, so two changes come one after the other.

mod leases;
mod rows;
#[cfg(test)]
mod tests;

use super::{
    Begun, Change, Database, StoreError, as_limit, commands::in_change, database::with_pool,
    failed, projects, random,
};
use crate::domain::{
    Answer, Attempt, Command, Execution, ExecutionState, Executions, Filter, Kept, Listed, Pinned,
    ReadGraph, Refusal, Render, Span, Step, StepState,
};
use chrono::{DateTime, SubsecRound as _, Utc};
use rows::Row;

/// The columns of a `Row`, and the rows that `$tail` says.
macro_rules! select {
    ($tail:literal) => {
        concat!(
            "SELECT id, project_id, ticket_id, workflow_id, workflow_version, graph_digest, \
             settings_digest, published_at, revision, state, ending, ending_reason, created_at, \
             started_at, ended_at FROM executions ",
            $tail
        )
    };
}

const GET: &str = select!("WHERE id = $1");
const LIST: &str = select!(
    "WHERE ($1 IS NULL OR project_id = $1) AND ($2 IS NULL OR ticket_id = $2) \
     AND ($3 IS NULL OR $3 LIKE '%,' || state || ',%') AND ($4 IS NULL OR id < $4) \
     ORDER BY id DESC LIMIT $5"
);
const GRAPH: &str = "SELECT graph FROM executions WHERE id = $1";
const ATTEMPTS: &str = "SELECT number, step, visit, attempt, state, outcome, follows, stopping, \
    stuck, started_at, ended_at FROM attempts WHERE execution_id = $1 ORDER BY number";

/// The times of an attempt that is now `state`. One that is given back to wait
/// for a Host begins again.
fn attempt_span(span: Span, state: StepState, now: DateTime<Utc>) -> Span {
    let is_over = state.is_over() || state.is_cut_off();
    match state {
        StepState::Queued | StepState::Leased => Span::default(),
        _ => Span {
            started_at: span
                .started_at
                .or_else(|| (state == StepState::Running).then_some(now)),
            ended_at: span.ended_at.or_else(|| is_over.then_some(now)),
        },
    }
}

/// The times of an Execution. One that was cancelled before it began has no
/// beginning.
fn whole_span(span: Span, state: ExecutionState, now: DateTime<Utc>) -> Span {
    let is_begun = matches!(state, ExecutionState::Running | ExecutionState::Waiting);
    Span {
        started_at: span.started_at.or_else(|| is_begun.then_some(now)),
        ended_at: span.ended_at.or_else(|| state.is_over().then_some(now)),
    }
}

async fn add(change: &mut Change, id: &str, with: Pinned<'_>) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO executions (id, project_id, ticket_id, workflow_id, \
        workflow_version, graph, graph_digest, published_at, settings, settings_digest, \
        revision, state, created_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 0, 'queued', $11)";
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(id).bind(with.project).bind(with.ticket);
        let add = add.bind(with.workflow).bind(with.version);
        let add = add.bind(with.graph).bind(with.graph_digest).bind(with.published_at);
        let add = add.bind(with.settings).bind(with.settings_digest).bind(Utc::now());
        add.execute(connection).await?;
    });
    Ok(())
}

/// Lock the row until the change ends. False when there is none.
async fn lock(change: &mut Change, id: &str) -> Result<bool, StoreError> {
    const LOCK: &str = "UPDATE executions SET revision = revision WHERE id = $1";
    let locked = in_change!(change, connection => {
        sqlx::query(LOCK).bind(id).execute(connection).await?.rows_affected()
    });
    Ok(locked > 0)
}

async fn load(change: &mut Change, id: &str) -> Result<Kept, Refusal> {
    let (row, graph, attempts) = in_change!(change, connection => {
        let row = sqlx::query_as(GET).bind(id).fetch_optional(&mut *connection).await;
        let row: Row = row.map_err(StoreError::from)?.ok_or(Refusal::NotFound)?;
        let graph = sqlx::query_scalar(GRAPH).bind(id).fetch_one(&mut *connection).await;
        let all = sqlx::query_as(ATTEMPTS).bind(id).fetch_all(connection).await;
        (row, graph.map_err(StoreError::from)?, all.map_err(StoreError::from)?)
    });
    rows::kept(row, graph, attempts)
}

async fn save(change: &mut Change, kept: &Kept) -> Result<(), Refusal> {
    const SET: &str = "UPDATE executions SET state = $1, ending = $2, ending_reason = $3, \
        started_at = $4, ended_at = $5, revision = $6 WHERE id = $7";
    let (span, ending) = (kept.header.span, kept.execution.ending.as_ref());
    let (state, why) = (
        ending.map(|ending| ending.state.as_str()),
        ending.and_then(|ending| ending.why.as_deref()),
    );
    in_change!(change, connection => {
        let set = sqlx::query(SET).bind(kept.execution.state.as_str());
        let set = set.bind(state).bind(why);
        let set = set.bind(span.started_at).bind(span.ended_at);
        let set = set.bind(kept.header.revision).bind(&kept.header.id);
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
        save_attempt(change, &kept.header.id, one, span).await?;
        if !one.state.is_held() {
            leases::end(change, &kept.header.id, one.number, now).await?;
        }
        match kept.spans.get_mut(index) {
            Some(known) => *known = span,
            None => kept.spans.push(span),
        }
    }
    kept.header.span = whole_span(kept.header.span, next.state, now);
    kept.header.revision += 1;
    kept.execution = next;
    save(change, kept).await
}

/// Lock the Execution `id`, or refuse when there is none.
async fn lock_one(change: &mut Change, id: &str) -> Result<(), Refusal> {
    match lock(change, id).await? {
        true => Ok(()),
        false => Err(Refusal::NotFound),
    }
}

/// Change the Execution `id`, which is locked, and keep that in `change`.
async fn alter(
    change: &mut Change,
    id: &str,
    (read, step): (ReadGraph<'_>, Step<'_>),
) -> Result<Kept, Refusal> {
    let mut kept = load(change, id).await?;
    let mut next = kept.execution.clone();
    step(&read(&kept.graph)?, &mut next)?;
    replace(change, &mut kept, next).await?;
    Ok(kept)
}

async fn find(
    db: &Database,
    filter: &Filter,
    before: Option<&str>,
    limit: i64,
) -> Result<Vec<Row>, StoreError> {
    let states = filter.states.iter().map(|one| one.as_str());
    let states = states.fold(",".to_owned(), |all, one| all + one + ",");
    let states = (!filter.states.is_empty()).then_some(states);
    Ok(with_pool!(db, read, pool => {
        let list = sqlx::query_as(LIST).bind(&filter.project).bind(&filter.ticket);
        list.bind(states).bind(before).bind(limit).fetch_all(pool).await?
    }))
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
            lock_one(&mut change, id).await?;
            let kept = Box::pin(alter(&mut change, id, (read, step))).await?;
            change.commit().await?;
            Ok(kept)
        })
    }

    fn list<'a>(
        &'a self,
        filter: &'a Filter,
        before: Option<&'a str>,
        limit: usize,
    ) -> Answer<'a, Vec<Listed>> {
        Box::pin(async move {
            let found = find(self, filter, before, as_limit(limit)?).await?;
            found.into_iter().map(rows::listed).collect()
        })
    }

    fn command<'a>(
        &'a self,
        command: Command,
        id: &'a str,
        by: (ReadGraph<'a>, Step<'a>),
        answer: Render<'a, Kept>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            lock_one(work.change(), id).await?;
            let kept = Box::pin(alter(work.change(), id, by)).await?;
            work.finish(answer(kept)?).await
        })
    }
}
