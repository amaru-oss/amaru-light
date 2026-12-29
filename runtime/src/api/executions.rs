//! Executions: what they run, how far they are, and the two things that a person
//! can do about one.

use super::{
    Api, Body, Failure, Page,
    answer::{text, typed},
    auth::time,
    request::{States, StepOf, Tickets, Ulid, invalid},
    stored,
};
use crate::{
    domain::{
        Attempt, Ending, Execution, ExecutionState, Filter, Header, Kept, Listed, NotNow, Refusal,
        Span, StepState,
    },
    graph,
};
use amaru_contracts::types::{
    RuntimeCommand, RuntimeExecution, RuntimeExecutionList, RuntimeStepAttemptList,
    RuntimeWorkflowVersion,
};
use amaru_workflow::{model::Graph, plan::Outcome};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The most characters of a summary or an error, and of a file's name, that the contract
/// has room for, and the most files, questions and outputs.
const TEXT: usize = 20_000;
const FILE: usize = 1000;
const QUESTION: usize = 4000;
const FILES: usize = 1000;
const QUESTIONS: usize = 20;
const OUTPUTS: usize = 50;

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

fn put_times(shown: &mut Value, span: Span) {
    for (name, at) in [("startedAt", span.started_at), ("endedAt", span.ended_at)] {
        if let Some(at) = at {
            shown[name] = json!(time(at));
        }
    }
}

fn header(header: &Header, state: ExecutionState, ending: Option<&Ending>) -> Value {
    let mut shown = json!({
        "id": header.id,
        "projectId": header.project,
        "ticketId": header.ticket,
        "workflowId": header.workflow,
        "workflowVersion": header.version,
        "workflowDigest": header.graph_digest,
        "settingsDigest": header.settings_digest,
        "state": state.as_str(),
        "stopping": ending.is_some() && !state.is_over(),
        "createdAt": time(header.created_at),
    });
    put_times(&mut shown, header.span);
    if state == ExecutionState::Failed {
        let why = ending.and_then(|ending| ending.why.as_deref());
        let why = why.filter(|why| !why.is_empty());
        let why = why.unwrap_or("The workflow ended as failed.");
        shown["error"] = json!({ "code": "workflow_failed", "message": cut(why, TEXT) });
    }
    shown
}

/// Why an attempt failed, in the words that there are.
fn error(one: &Attempt) -> Option<Value> {
    let outcome = one.outcome.as_ref();
    let said = outcome.and_then(|outcome| outcome.error.as_deref());
    let said = said.or_else(|| outcome.map(|outcome| outcome.summary.as_str()));
    let said = said.filter(|said| !said.is_empty());
    let message = said.unwrap_or("The Step failed and did not say why.");
    let error = json!({ "code": "step_failed", "message": cut(message, TEXT) });
    (one.state == StepState::Failed).then_some(error)
}

/// A step of the graph `node`, with the last attempt at it.
fn step(node: &Value, kept: &Kept) -> Value {
    let mut shown = json!({
        "stepId": node["id"],
        "name": node["name"],
        "kind": node["kind"],
        "state": StepState::Pending.as_str(),
    });
    let all = kept.execution.attempts.iter().zip(&kept.spans);
    let last = all.rev().find(|(one, _)| node["id"] == one.step.as_str());
    if let Some((one, span)) = last {
        shown["state"] = json!(one.state.as_str());
        shown["visit"] = json!(one.visit);
        shown["attempt"] = json!(one.attempt);
        put_times(&mut shown, *span);
        if let Some(error) = error(one) {
            shown["error"] = error;
        }
    }
    shown
}

/// The nodes of the graph as the contract has them.
fn nodes(kept: &Kept) -> Result<Vec<Value>, Refusal> {
    let mut document: Value = serde_json::from_str(&kept.graph).map_err(super::answer::broken)?;
    typed(document["nodes"].take())
}

fn shown(kept: &Kept) -> Result<RuntimeExecution, Refusal> {
    let Execution { state, ending, .. } = &kept.execution;
    let mut shown = header(&kept.header, *state, ending.as_ref());
    let steps = nodes(kept)?;
    shown["steps"] = steps.iter().map(|node| step(node, kept)).collect();
    typed(shown)
}

fn outcome(outcome: &Outcome) -> Value {
    let files = outcome.files.iter().filter(|file| !file.is_empty());
    let files = files.take(FILES).map(|file| cut(file, FILE));
    let questions = outcome.questions.iter().filter(|one| !one.text.is_empty());
    let questions = questions.take(QUESTIONS);
    let questions = questions
        .map(|one| json!({ "text": cut(&one.text, QUESTION), "essential": one.essential }));
    let outputs = outcome.outputs.iter().take(OUTPUTS);
    json!({
        "kind": outcome.kind,
        "summary": cut(&outcome.summary, TEXT),
        "outputs": outputs.map(|(name, value)| (name.clone(), value.clone())).collect::<Map<_, _>>(),
        "files": files.collect::<Vec<_>>(),
        "questions": questions.collect::<Vec<_>>(),
    })
}

fn attempt(id: &str, one: &Attempt, span: Span) -> Value {
    let mut shown = json!({
        "attemptId": format!("{id}-{}", one.number),
        "executionId": id,
        "stepId": one.step,
        "visit": one.visit,
        "attempt": one.attempt,
        "state": one.state.as_str(),
    });
    put_times(&mut shown, span);
    if let Some(result) = &one.outcome {
        shown["outcome"] = outcome(result);
    }
    if let Some(error) = error(one) {
        shown["error"] = error;
    }
    shown
}

pub async fn list(
    State(api): State<Arc<Api>>,
    Tickets { project, ticket }: Tickets,
    States(states): States,
    page: Page,
) -> Result<Json<RuntimeExecutionList>, Failure> {
    let filter = Filter {
        project,
        ticket,
        states,
    };
    let before = page.after.as_deref();
    let found = api.executions.list(&filter, before, page.look_up()).await?;
    let (found, next) = page.cut(found, |one| &one.header.id);
    let shown = |one: &Listed| header(&one.header, one.state, one.ending.as_ref());
    let mut list = json!({ "items": found.iter().map(shown).collect::<Vec<_>>() });
    if let Some(next) = next {
        list["nextCursor"] = json!(next);
    }
    Ok(Json(typed(list)?))
}

pub async fn get(
    State(api): State<Arc<Api>>,
    Ulid(id): Ulid,
) -> Result<Json<RuntimeExecution>, Failure> {
    Ok(Json(shown(&api.executions.get(&id).await?)?))
}

/// The version as it was when the Execution started: the workflow can be gone.
pub async fn workflow(
    State(api): State<Arc<Api>>,
    Ulid(id): Ulid,
) -> Result<Json<RuntimeWorkflowVersion>, Failure> {
    let kept = api.executions.get(&id).await?;
    let graph: Value = serde_json::from_str(&kept.graph).map_err(super::answer::broken)?;
    Ok(Json(typed(json!({
        "workflowId": kept.header.workflow,
        "version": kept.header.version,
        "state": "published",
        "graph": graph,
        "issues": [],
        "publishedAt": time(kept.header.published_at),
        "digest": kept.header.graph_digest,
    }))?))
}

pub async fn attempts(
    State(api): State<Arc<Api>>,
    StepOf(id, step): StepOf,
    page: Page,
) -> Result<Json<RuntimeStepAttemptList>, Failure> {
    let kept = api.executions.get(&id).await?;
    if !nodes(&kept)?.iter().any(|node| node["id"] == step.as_str()) {
        return Err(Refusal::NotFound.into());
    }
    let after = page.after.as_deref().map(str::parse::<i64>).transpose();
    let after = after.map_err(|_| invalid("cursor is not a nextCursor of this list", "cursor"))?;
    let all = kept.execution.attempts.iter().zip(&kept.spans);
    let of_step = all.filter(|(one, _)| one.step == step && Some(one.number) > after);
    let found = of_step.take(page.look_up());
    let found = found.map(|(one, span)| (one.number.to_string(), attempt(&id, one, *span)));
    let (found, next) = page.cut(found.collect(), |(number, _)| number);
    let items: Vec<Value> = found.into_iter().map(|(_, one)| one).collect();
    let mut list = json!({ "items": items });
    if let Some(next) = next {
        list["nextCursor"] = json!(next);
    }
    Ok(Json(typed(list)?))
}

const fn not_now(error: NotNow) -> Refusal {
    match error {
        NotNow::Unknown => Refusal::NotFound,
        NotNow::Ending => Refusal::Conflict("this Execution is over, or it is ending"),
        NotNow::State(_) => Refusal::Conflict("this Step did not stop, so it cannot run again"),
    }
}

fn answer(kept: &Kept) -> Result<String, Refusal> {
    text(&shown(kept)?)
}

pub async fn cancel(
    State(api): State<Arc<Api>>,
    Ulid(id): Ulid,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    let command = body.command("cancelExecution")?;
    let step = |_: &Graph, it: &mut Execution| it.cancel().map_err(not_now);
    let by = (&graph::stored as _, &step as _);
    let cancelled = api
        .executions
        .command(command, &id, by, &|kept| answer(&kept));
    Ok(stored(StatusCode::ACCEPTED, cancelled.await?))
}

pub async fn retry(
    State(api): State<Arc<Api>>,
    StepOf(id, name): StepOf,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    let command = body.command("retryStep")?;
    let step = |_: &Graph, it: &mut Execution| it.retry_step(&name).map_err(not_now);
    let by = (&graph::stored as _, &step as _);
    let retried = api
        .executions
        .command(command, &id, by, &|kept| answer(&kept));
    Ok(stored(StatusCode::ACCEPTED, retried.await?))
}
