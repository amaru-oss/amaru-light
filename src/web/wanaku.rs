//! Wanaku under `/api/wanaku`: what the MCP page shows of it and changes
//! there. Each request asks Wanaku's management API, which has no
//! authentication, so only these routes lead to it, behind the page's token.

use super::{
    Web,
    api::{ApiError, ApiResult},
    roles::cleaned,
};
use crate::wanaku::{
    Client, Forward,
    manage::{Entry, ForwardSpec, Inventory, Kind, Refused},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/wanaku", get(inventory))
        .route("/api/wanaku/{kind}/{name}", patch(set_enabled))
        .route("/api/wanaku/forwards", post(add))
        .route("/api/wanaku/forwards/{name}", put(change).delete(remove))
        .route("/api/wanaku/forwards/{name}/refreshes", post(refresh))
}

/// The client while Wanaku is on.
fn client(web: &Web) -> Result<Client<'_>, ApiError> {
    let settings = web.svc.settings.daemon.wanaku.on();
    settings
        .map(Client::new)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "Wanaku is turned off".to_owned()))
}

/// Wanaku's own refusal keeps its meaning; that it did not answer, or could
/// not reach a server, is a bad gateway and not a failure of the daemon.
fn failed(error: &anyhow::Error) -> ApiError {
    let status = match error.downcast_ref::<Refused>().map(|r| r.status) {
        Some(400 | 422) => StatusCode::UNPROCESSABLE_ENTITY,
        Some(404) => StatusCode::NOT_FOUND,
        Some(409) => StatusCode::CONFLICT,
        _ => StatusCode::BAD_GATEWAY,
    };
    ApiError::new(status, format!("{error:#}"))
}

async fn inventory(State(web): State<Web>) -> ApiResult<Inventory> {
    let found = Box::pin(client(&web)?.inventory()).await;
    found.map(Json).map_err(|e| failed(&e))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    namespace: String,
    enabled: bool,
}

async fn set_enabled(
    State(web): State<Web>,
    Path((kind, name)): Path<(Kind, String)>,
    Json(to): Json<Switch>,
) -> ApiResult<Entry> {
    let entry = client(&web)?
        .set_enabled(kind, &to.namespace, &name, to.enabled)
        .await;
    entry.map(Json).map_err(|e| failed(&e))
}

/// Refuse the id of an MCP server, also of one that is disabled and so has
/// no forward: enabling it would find its name taken.
fn free(web: &Web, name: &str) -> Result<(), ApiError> {
    let Some(server) = web.svc.store.mcp_server(name)? else {
        return Ok(());
    };
    let why = format!(
        "{name} is the id of the MCP server {}: choose another name",
        server.spec.name
    );
    Err(ApiError::new(StatusCode::CONFLICT, why))
}

async fn add(State(web): State<Web>, Json(spec): Json<ForwardSpec>) -> ApiResult<Forward> {
    let client = client(&web)?;
    let spec = cleaned(spec.clean())?;
    cleaned(spec.check_name())?;
    free(&web, &spec.name)?;
    let added = client.add_forward(&spec).await;
    added.map(Json).map_err(|e| failed(&e))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    address: String,
    namespace: String,
}

async fn change(
    State(web): State<Web>,
    Path(name): Path<String>,
    Json(to): Json<Place>,
) -> ApiResult<Forward> {
    let spec = ForwardSpec {
        name,
        address: to.address,
        namespace: to.namespace,
    };
    let spec = cleaned(spec.clean())?;
    let changed = client(&web)?.change_forward(&spec).await;
    changed.map(Json).map_err(|e| failed(&e))
}

async fn remove(State(web): State<Web>, Path(name): Path<String>) -> ApiResult<Value> {
    let removed = client(&web)?.remove_forward(&name).await;
    removed.map_err(|e| failed(&e))?;
    Ok(Json(json!({ "deleted": name })))
}

async fn refresh(State(web): State<Web>, Path(name): Path<String>) -> ApiResult<Forward> {
    let refreshed = client(&web)?.refresh(&name).await;
    refreshed.map(Json).map_err(|e| failed(&e))
}
