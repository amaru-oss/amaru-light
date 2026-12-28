//! Roles. What the operator wrote is stored as the JSON of the contract.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    answer::{broken, text, typed},
    auth::time,
    request::{invalid, named},
    stored,
};
use crate::domain::{Refusal, Role, RoleText};
use amaru_contracts::types::{RuntimeCreateRole, RuntimeRole, RuntimeRoleList, RuntimeUpdateRole};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

fn shown(role: &Role) -> Result<RuntimeRole, Refusal> {
    let mut shown: Map<String, Value> = serde_json::from_str(&role.text).map_err(broken)?;
    shown.extend([
        ("id".to_owned(), json!(role.id)),
        ("builtin".to_owned(), json!(role.builtin)),
        ("revision".to_owned(), json!(role.revision)),
        ("createdAt".to_owned(), json!(time(role.created_at))),
        ("updatedAt".to_owned(), json!(time(role.updated_at))),
    ]);
    typed(shown.into())
}

/// What a request says about a role: the JSON to store, and its resources.
fn written(given: &impl Serialize) -> Result<(String, Vec<String>), Failure> {
    let given = serde_json::to_value(given).map_err(broken)?;
    let mut role: Map<String, Value> = typed(given)?;
    role.remove("idempotencyKey");
    role.remove("expectedRevision");
    let name = role.get("name").and_then(Value::as_str);
    let name = named(name.unwrap_or_default())?.to_owned();
    role.insert("name".to_owned(), name.into());
    if role
        .get("mcpServerIds")
        .is_some_and(|ids| *ids != json!([]))
    {
        // The operations for MCP servers are not built yet.
        return Err(invalid(
            "there is no such MCP server",
            "condition@/mcpServerIds/0",
        ));
    }
    let resources = role.get("resourceIds").cloned();
    let resources = typed(resources.unwrap_or_else(|| json!([])))?;
    Ok((text(&role)?, resources))
}

pub async fn list(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeRoleList>, Failure> {
    let found = api.roles.list(page.after.as_deref(), page.look_up());
    let (found, next_cursor) = page.cut(found.await?, |role| &role.id);
    let items = found.iter().map(shown).collect::<Result<_, _>>()?;
    Ok(Json(RuntimeRoleList { items, next_cursor }))
}

pub async fn get(State(api): State<Arc<Api>>, Id(id): Id) -> Result<Json<RuntimeRole>, Failure> {
    Ok(Json(shown(&api.roles.get(&id).await?)?))
}

pub async fn create(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCreateRole>,
) -> Result<Response, Failure> {
    let command = body.command("createRole")?;
    let (json, resources) = written(&body.value)?;
    let role = RoleText {
        json: &json,
        resources: &resources,
    };
    let answer = |role| text(&shown(&role)?);
    let created = api.roles.create(command, role, &answer).await?;
    Ok(stored(StatusCode::CREATED, created))
}

pub async fn update(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeUpdateRole>,
) -> Result<Json<RuntimeRole>, Failure> {
    let (json, resources) = written(&body.value)?;
    let role = RoleText {
        json: &json,
        resources: &resources,
    };
    let changed = api.roles.update(&id, body.value.expected_revision, role);
    Ok(Json(shown(&changed.await?)?))
}

pub async fn delete(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    Revision(expected): Revision,
) -> Result<StatusCode, Failure> {
    api.roles.delete(&id, expected).await?;
    Ok(StatusCode::NO_CONTENT)
}
