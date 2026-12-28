//! Operations: what they say, how to answer one, and how to stop one.

use super::{
    Api, Body, Failure,
    answer::{text, typed},
    auth::time,
    request::{OperationId, invalid},
    stored,
};
use crate::domain::{Operation, OperationKind, OperationState, Refusal};
use amaru_contracts::types::{RuntimeCommand, RuntimeOperation, RuntimeOperationInput};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde_json::json;
use std::sync::Arc;

fn shown(operation: &Operation) -> Result<RuntimeOperation, Refusal> {
    let mut shown = json!({
        "operationId": operation.id,
        "kind": match operation.kind {
            OperationKind::Install => "driver_install",
            OperationKind::Uninstall => "driver_uninstall",
            OperationKind::SignIn => "account_sign_in",
            OperationKind::SignOut => "account_sign_out",
        },
        "state": match operation.state {
            OperationState::Running => "running",
            OperationState::Succeeded => "succeeded",
            OperationState::Failed => "failed",
            OperationState::Cancelled => "cancelled",
        },
        "startedAt": time(operation.started_at),
        "output": operation.output,
        "awaitingInput": operation.takes_input,
    });
    if let Some(ended) = operation.ended_at {
        shown["endedAt"] = json!(time(ended));
    }
    if let Some(reason) = &operation.reason {
        shown["error"] = json!({ "code": reason.code, "message": reason.message });
    }
    typed(shown)
}

/// The answer to a command about an operation.
pub(super) fn answer(operation: &Operation) -> Result<String, Refusal> {
    text(&shown(operation)?)
}

pub async fn get(
    State(api): State<Arc<Api>>,
    OperationId(id): OperationId,
) -> Result<Json<RuntimeOperation>, Failure> {
    Ok(Json(shown(&api.operations.get(&id).await?)?))
}

pub async fn cancel(
    State(api): State<Arc<Api>>,
    OperationId(id): OperationId,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    let command = body.command("cancelOperation")?;
    let render = |one| answer(&one);
    let cancelled = api.operations.cancel(command, &id, &render);
    Ok(stored(StatusCode::ACCEPTED, cancelled.await?))
}

/// No command, as a digest of the text would be stored.
pub async fn input(
    State(api): State<Arc<Api>>,
    OperationId(id): OperationId,
    body: Body<RuntimeOperationInput>,
) -> Result<StatusCode, Failure> {
    let line = body.value.text.trim_end_matches(['\r', '\n']);
    if line.contains(char::is_control) {
        return Err(invalid("the input is one line of text", "pattern@/text"));
    }
    api.operations.input(&id, line).await?;
    Ok(StatusCode::NO_CONTENT)
}
