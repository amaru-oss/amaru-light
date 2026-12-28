//! Plugins under `/api/plugins`. A plugin file is the body of a request as it
//! is, and never leaves the daemon again. No answer holds a secret's value,
//! only which of Amaru's secrets a plugin uses and which have none.

use super::{
    Web,
    api::{ApiError, ApiResult},
    roles::{cleaned, not_found},
};
use crate::{
    plugins::{Approval, Plugin, PluginVersion, host},
    process,
    scheduler::log,
};
use amaru_plugin::manifest::{MAX_FILE, Manifest};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::{delete, get, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/plugins", get(plugins).post(add))
        .layer(DefaultBodyLimit::max(MAX_FILE))
        .route(
            "/api/plugins/{id}",
            get(plugin).patch(update).delete(remove),
        )
        .route(
            "/api/plugins/{id}/versions/{version}",
            delete(remove_version),
        )
        .route(
            "/api/plugins/{id}/versions/{version}/approval",
            put(approve),
        )
}

fn found(web: &Web, id: &str) -> Result<Plugin, ApiError> {
    web.svc
        .store
        .plugin(id)?
        .ok_or_else(|| not_found("plugin", id))
}

fn found_version(web: &Web, id: &str, version: &str) -> Result<PluginVersion, ApiError> {
    let mut versions = found(web, id)?.versions.into_iter();
    versions
        .find(|v| v.version == version)
        .ok_or_else(|| not_found("version", &format!("{version} of {id}")))
}

/// A plugin with the workflows that run each version, and the secrets it uses
/// that have no value.
pub(super) fn view(web: &Web, plugin: &Plugin) -> Result<Value, ApiError> {
    let mut shown = serde_json::to_value(plugin).map_err(anyhow::Error::from)?;
    for (i, v) in plugin.versions.iter().enumerate() {
        let used_by = web.svc.store.plugin_users(&plugin.id, Some(&v.version))?;
        let missing = v.missing_secrets(&|name| process::env_var(name).is_some());
        shown["versions"][i]["used_by"] = json!(used_by);
        shown["versions"][i]["missing_secrets"] = json!(missing);
    }
    Ok(shown)
}

async fn plugins(State(web): State<Web>) -> ApiResult<Vec<Value>> {
    let all = web.svc.store.plugins()?;
    let shown = all.iter().map(|p| view(&web, p));
    Ok(Json(shown.collect::<Result<_, _>>()?))
}

async fn plugin(State(web): State<Web>, Path(id): Path<String>) -> ApiResult<Value> {
    Ok(Json(view(&web, &found(&web, &id)?)?))
}

/// Install the plugin file in the body.
async fn add(State(web): State<Web>, file: Bytes) -> ApiResult<Value> {
    let manifest = cleaned(Manifest::read(&file))?;
    loads(&web, &file).await?;
    let added = cleaned(web.svc.store.add_plugin(&manifest, &file, ""))?;
    installed(&manifest, "a file");
    Ok(Json(view(&web, &added)?))
}

/// Refuse a plugin file that does not load.
pub(super) async fn loads(web: &Web, file: &[u8]) -> Result<(), ApiError> {
    let checked = Box::pin(host::check(&web.svc.plugin_host, file)).await?;
    checked.map_err(|why| {
        let why = format!("the plugin does not load: {why}");
        ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, why)
    })
}

pub(super) fn installed(manifest: &Manifest, from: &str) {
    let Manifest { id, version, .. } = manifest;
    log(&format!("plugins: installed {id} {version} from {from}"));
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    enabled: bool,
}

async fn update(
    State(web): State<Web>,
    Path(id): Path<String>,
    Json(change): Json<Change>,
) -> ApiResult<Value> {
    found(&web, &id)?;
    web.svc.store.enable_plugin(&id, change.enabled)?;
    let now = if change.enabled { "on" } else { "off" };
    log(&format!("plugins: turned {id} {now}"));
    Ok(Json(view(&web, &found(&web, &id)?)?))
}

/// Approve the addresses and secrets of a version. A step that runs already
/// goes on with what it started with.
async fn approve(
    State(web): State<Web>,
    Path((id, version)): Path<(String, String)>,
    Json(approval): Json<Approval>,
) -> ApiResult<Value> {
    let v = found_version(&web, &id, &version)?;
    let approval = cleaned(approval.clean(&v.manifest))?;
    web.svc.store.approve_plugin(&id, &version, &approval)?;
    let hosts: Vec<&str> = approval.hosts.values().map(String::as_str).collect();
    log(&format!(
        "plugins: {id} {version} may call {}",
        hosts.join(", ")
    ));
    Ok(Json(view(&web, &found(&web, &id)?)?))
}

async fn remove(State(web): State<Web>, Path(id): Path<String>) -> ApiResult<Value> {
    found(&web, &id)?;
    cleaned(web.svc.store.remove_plugin(&id))?;
    log(&format!("plugins: removed {id}"));
    Ok(Json(json!({ "deleted": id })))
}

async fn remove_version(
    State(web): State<Web>,
    Path((id, version)): Path<(String, String)>,
) -> ApiResult<Value> {
    found_version(&web, &id, &version)?;
    cleaned(web.svc.store.remove_plugin_version(&id, &version))?;
    log(&format!("plugins: removed {id} {version}"));
    Ok(Json(json!({ "deleted": version })))
}
