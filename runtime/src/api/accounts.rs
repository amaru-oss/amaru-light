//! Accounts. Signing in to one is not built yet, so nobody knows whether one is.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    answer::{text, typed},
    auth::time,
    request::named,
    stored,
};
use crate::domain::{Account, AccountEdit, NewAccount, Refusal};
use amaru_contracts::types::{
    RuntimeAccount, RuntimeAccountList, RuntimeCreateAccount, RuntimeUpdateAccount,
};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde_json::json;
use std::sync::Arc;

fn shown(account: &Account) -> Result<RuntimeAccount, Refusal> {
    typed(json!({
        "id": account.id,
        "revision": account.revision,
        "createdAt": time(account.created_at),
        "updatedAt": time(account.updated_at),
        "name": account.name,
        "driverId": account.driver,
        "method": account.method,
        "signedIn": "unknown",
        "projectIds": account.projects,
    }))
}

pub async fn list(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeAccountList>, Failure> {
    let found = api.accounts.list(page.after.as_deref(), page.look_up());
    let (found, next_cursor) = page.cut(found.await?, |account| &account.id);
    let items = found.iter().map(shown).collect::<Result<_, _>>()?;
    Ok(Json(RuntimeAccountList { items, next_cursor }))
}

pub async fn get(State(api): State<Arc<Api>>, Id(id): Id) -> Result<Json<RuntimeAccount>, Failure> {
    Ok(Json(shown(&api.accounts.get(&id).await?)?))
}

pub async fn create(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCreateAccount>,
) -> Result<Response, Failure> {
    let command = body.command("createAccount")?;
    let given = body.value;
    let method: String = typed(json!(given.method))?;
    let new = NewAccount {
        driver: &given.driver_id,
        name: named(&given.name)?,
        method: &method,
        projects: given.project_ids.as_ref().map_or(&[], |ids| ids),
    };
    let answer = |account| text(&shown(&account)?);
    let created = api.accounts.create(command, new, &answer).await?;
    Ok(stored(StatusCode::CREATED, created))
}

pub async fn update(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeUpdateAccount>,
) -> Result<Json<RuntimeAccount>, Failure> {
    let given = body.value;
    let edit = AccountEdit {
        name: given.name.as_deref().map(named).transpose()?,
        projects: given.project_ids.as_ref().map(|ids| ids.as_slice()),
    };
    let changed = api.accounts.update(&id, given.expected_revision, edit);
    Ok(Json(shown(&changed.await?)?))
}

pub async fn delete(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    Revision(expected): Revision,
) -> Result<StatusCode, Failure> {
    api.accounts.delete(&id, expected).await?;
    Ok(StatusCode::NO_CONTENT)
}
