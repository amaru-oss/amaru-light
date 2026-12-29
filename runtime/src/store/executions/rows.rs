//! The rows of the two tables, and the words in them: those of the contract.

use crate::domain::{
    Attempt, Ending, Execution, ExecutionState, Header, Kept, Listed, Refusal, Span, StepState,
};
use chrono::{DateTime, Utc};

type Time = Option<DateTime<Utc>>;

#[derive(Debug, sqlx::FromRow)]
pub struct Row {
    id: String,
    project_id: String,
    ticket_id: String,
    workflow_id: String,
    workflow_version: i64,
    graph_digest: String,
    settings_digest: String,
    published_at: DateTime<Utc>,
    revision: i64,
    state: String,
    ending: Option<String>,
    ending_reason: Option<String>,
    created_at: DateTime<Utc>,
    started_at: Time,
    ended_at: Time,
}

#[derive(Debug, sqlx::FromRow)]
pub struct AttemptRow {
    number: i64,
    step: String,
    visit: i64,
    attempt: i64,
    state: String,
    outcome: Option<String>,
    follows: Option<i64>,
    stopping: bool,
    stuck: bool,
    started_at: Time,
    ended_at: Time,
}

fn unknown(what: &str) -> Refusal {
    Refusal::Failed(format!("the database has an execution with {what}").into())
}

fn step_state(word: &str) -> Result<StepState, Refusal> {
    let found = StepState::ALL.into_iter().find(|one| one.as_str() == word);
    found.ok_or_else(|| unknown(&format!("a step that is {word:?}")))
}

fn state(word: &str) -> Result<ExecutionState, Refusal> {
    let found = ExecutionState::ALL
        .into_iter()
        .find(|one| one.as_str() == word);
    found.ok_or_else(|| unknown(&format!("the state {word:?}")))
}

fn count(number: i64) -> Result<u32, Refusal> {
    u32::try_from(number).map_err(|_| unknown(&format!("attempt {number}")))
}

fn attempt(row: AttemptRow) -> Result<(Attempt, Span), Refusal> {
    let outcome = row.outcome.as_deref().map(serde_json::from_str).transpose();
    let one = Attempt {
        number: row.number,
        step: row.step,
        visit: count(row.visit)?,
        attempt: count(row.attempt)?,
        state: step_state(&row.state)?,
        outcome: outcome.map_err(|e| Refusal::Failed(Box::new(e)))?,
        follows: row.follows,
        stopping: row.stopping,
        stuck: row.stuck,
    };
    let span = Span {
        started_at: row.started_at,
        ended_at: row.ended_at,
    };
    Ok((one, span))
}

pub fn listed(row: Row) -> Result<Listed, Refusal> {
    let why = row.ending_reason;
    let ending = row.ending.as_deref().map(state).transpose()?;
    let header = Header {
        id: row.id,
        project: row.project_id,
        ticket: row.ticket_id,
        workflow: row.workflow_id,
        version: row.workflow_version,
        graph_digest: row.graph_digest,
        settings_digest: row.settings_digest,
        published_at: row.published_at,
        revision: row.revision,
        created_at: row.created_at,
        span: Span {
            started_at: row.started_at,
            ended_at: row.ended_at,
        },
    };
    Ok(Listed {
        header,
        state: state(&row.state)?,
        ending: ending.map(|state| Ending { state, why }),
    })
}

pub fn kept(row: Row, graph: String, attempts: Vec<AttemptRow>) -> Result<Kept, Refusal> {
    let attempts: Result<Vec<_>, _> = attempts.into_iter().map(attempt).collect();
    let (attempts, spans) = attempts?.into_iter().unzip();
    let Listed {
        header,
        state,
        ending,
    } = listed(row)?;
    Ok(Kept {
        header,
        graph,
        execution: Execution {
            state,
            attempts,
            ending,
        },
        spans,
    })
}
