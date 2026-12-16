//! MCP servers under `/api/mcp-servers`, and the catalog of the servers
//! Amaru can set up under `/api/mcp-catalog`. An unsaved server is tested
//! with `POST /api/mcp-test`, outside `/api/mcp-servers/`, so that the route
//! shadows no server's id.
//!
//! No answer holds a secret's value: a server's values keep their
//! `${NAME}` references, and a test's error is redacted.

use super::{
    Web,
    api::{ApiError, ApiResult},
    roles::{cleaned, not_found},
};
use crate::{
    configure,
    mcp::{McpServer, McpServerSpec, McpTest, catalog, probe},
    process, scheduler, wanaku,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/mcp-servers", get(servers).post(create))
        .route("/api/mcp-test", post(test_spec))
        .route(
            "/api/mcp-servers/{id}",
            get(server).put(update).delete(delete),
        )
        .route("/api/mcp-servers/{id}/test", post(test_saved))
        .route("/api/mcp-servers/{id}/roles", put(set_roles))
        .route("/api/roles/{id}/mcp-servers", put(set_role_servers))
        .route("/api/mcp-catalog", get(entries))
        .route("/api/mcp-catalog/{key}", post(add_entry))
}

fn found(web: &Web, id: &str) -> Result<McpServer, ApiError> {
    web.svc
        .store
        .mcp_server(id)?
        .ok_or_else(|| not_found("MCP server", id))
}

/// A server with the roles that link it, who uses it, and the secrets it
/// names that are not set. While Wanaku is on, `gateway` says how it
/// reaches agents through Wanaku.
fn view(web: &Web, server: McpServer, forwards: &Forwards) -> Result<Value, ApiError> {
    let roles = web.svc.store.mcp_server_roles(&server.id)?;
    let used_by = web.svc.store.mcp_server_users(&server.id)?;
    let missing = server.spec.missing(&|n| process::env_var(n).is_some());
    let gateway = forwards.as_ref().map(|f| gateway(&server, f));
    let mut v = serde_json::to_value(server).map_err(anyhow::Error::from)?;
    v["roles"] = json!(roles);
    v["used_by"] = json!(used_by);
    v["missing_secrets"] = json!(missing);
    if let Some(gateway) = gateway {
        v["gateway"] = gateway;
    }
    Ok(v)
}

/// Amaru's forwards while Wanaku is on: `None` when it is off, else the
/// forwards by name, or why they could not be read.
type Forwards = Option<Result<BTreeMap<String, wanaku::Forward>, String>>;

async fn forwards(web: &Web) -> Forwards {
    let settings = web.svc.settings.daemon.wanaku.on()?;
    Some(
        wanaku::statuses(settings)
            .await
            .map_err(|e| format!("{e:#}")),
    )
}

/// How `server` reaches agents through Wanaku: `state` is `disabled`,
/// `unsupported` (Wanaku cannot forward it), `unknown` (Wanaku did not
/// answer), `missing` (no forward yet), `available` or `unavailable`, and
/// `message` says why, or names the tools Wanaku skipped.
fn gateway(
    server: &McpServer,
    forwards: &Result<BTreeMap<String, wanaku::Forward>, String>,
) -> Value {
    if !server.spec.enabled {
        return json!({ "state": "disabled" });
    }
    if let Some(why) = wanaku::unsupported(&server.spec) {
        return json!({ "state": "unsupported", "message": why });
    }
    match forwards {
        Err(e) => json!({ "state": "unknown", "message": e }),
        Ok(all) => match all.get(&server.id) {
            None => json!({
                "state": "missing",
                "message": "Wanaku has no forward for it: save it again, or restart Amaru",
            }),
            Some(f) if f.available => json!({ "state": "available", "message": f.status }),
            Some(f) => json!({ "state": "unavailable", "message": f.status }),
        },
    }
}

/// Put the server's forward in step while Wanaku is on. The store keeps
/// the change either way: a failure is logged and shows on the server's
/// page, and the next start reconciles every forward.
async fn sync(web: &Web, id: &str) {
    let Some(settings) = web.svc.settings.daemon.wanaku.on() else {
        return;
    };
    if let Err(e) = wanaku::sync(settings, &web.svc.store, id).await {
        scheduler::log(&format!("wanaku: forward {id}: {e:#}"));
    }
}

/// A server after a change, with its forward put in step first.
async fn changed(web: &Web, server: McpServer) -> ApiResult<Value> {
    sync(web, &server.id).await;
    let forwards = forwards(web).await;
    Ok(Json(view(web, server, &forwards)?))
}

async fn servers(State(web): State<Web>) -> ApiResult<Vec<Value>> {
    let list = web.svc.store.mcp_servers()?;
    let forwards = forwards(&web).await;
    let out = list
        .into_iter()
        .map(|s| view(&web, s, &forwards))
        .collect::<Result<_, _>>()?;
    Ok(Json(out))
}

async fn server(State(web): State<Web>, Path(id): Path<String>) -> ApiResult<Value> {
    let s = found(&web, &id)?;
    let forwards = forwards(&web).await;
    Ok(Json(view(&web, s, &forwards)?))
}

/// A new server, and the roles that make it available.
#[derive(Debug, Deserialize)]
struct NewServer {
    #[serde(flatten)]
    spec: McpServerSpec,
    #[serde(default)]
    roles: Vec<String>,
}

fn check_roles(web: &Web, roles: &[String]) -> Result<(), ApiError> {
    for role in roles {
        web.svc
            .store
            .role(role)?
            .ok_or_else(|| not_found("role", role))?;
    }
    Ok(())
}

async fn create(State(web): State<Web>, Json(body): Json<NewServer>) -> ApiResult<Value> {
    let spec = cleaned(body.spec.clean())?;
    check_roles(&web, &body.roles)?;
    let s = web.svc.store.create_mcp_server(&spec, None, &body.roles)?;
    changed(&web, s).await
}

async fn update(
    State(web): State<Web>,
    Path(id): Path<String>,
    Json(spec): Json<McpServerSpec>,
) -> ApiResult<Value> {
    let current = found(&web, &id)?;
    let spec = cleaned(spec.clean())?;
    let entry = current.catalog.as_deref().and_then(catalog::entry);
    if entry.is_some_and(|e| !catalog::same_address(&e, &spec)) {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a catalog server keeps its transport, command and URL: add a custom server instead"
                .to_owned(),
        ));
    }
    let s = web.svc.store.update_mcp_server(&id, &spec)?;
    changed(&web, s).await
}

async fn delete(State(web): State<Web>, Path(id): Path<String>) -> ApiResult<Value> {
    found(&web, &id)?;
    web.svc
        .store
        .delete_mcp_server(&id)
        .map_err(|e| ApiError::rejected(&e))?;
    sync(&web, &id).await;
    Ok(Json(json!({ "deleted": id })))
}

/// Try a server that is not saved yet, as the form has it.
async fn test_spec(Json(spec): Json<McpServerSpec>) -> ApiResult<McpTest> {
    let spec = cleaned(spec.clean())?;
    Ok(Json(probe::test(&spec, &std::env::temp_dir()).await))
}

/// Try a saved server, and remember the result.
async fn test_saved(State(web): State<Web>, Path(id): Path<String>) -> ApiResult<McpTest> {
    let s = found(&web, &id)?;
    let result = probe::test(&s.spec, &std::env::temp_dir()).await;
    web.svc.store.record_mcp_test(&id, &result)?;
    Ok(Json(result))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RolesBody {
    roles: Vec<String>,
}

/// Make the server available to exactly the given roles.
async fn set_roles(
    State(web): State<Web>,
    Path(id): Path<String>,
    Json(body): Json<RolesBody>,
) -> ApiResult<Value> {
    found(&web, &id)?;
    check_roles(&web, &body.roles)?;
    let roles = web.svc.store.set_mcp_server_roles(&id, &body.roles)?;
    Ok(Json(json!({ "roles": roles })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ServersBody {
    servers: Vec<String>,
}

/// Make exactly the given servers available to a role.
async fn set_role_servers(
    State(web): State<Web>,
    Path(id): Path<String>,
    Json(body): Json<ServersBody>,
) -> ApiResult<crate::agents::Role> {
    web.svc
        .store
        .role(&id)?
        .ok_or_else(|| not_found("role", &id))?;
    for s in &body.servers {
        found(&web, s)?;
    }
    Ok(Json(
        web.svc.store.set_role_mcp_servers(&id, &body.servers)?,
    ))
}

/// The catalog, with which secrets are set and which entries are added.
async fn entries(State(web): State<Web>) -> ApiResult<Vec<Value>> {
    let added: Vec<String> = web
        .svc
        .store
        .mcp_servers()?
        .into_iter()
        .filter_map(|s| s.catalog)
        .collect();
    let out = catalog::entries()
        .into_iter()
        .map(|e| {
            let secrets: Vec<Value> = e
                .secrets
                .iter()
                .map(|s| {
                    json!({ "name": s.name, "required": s.required, "help": s.help,
                                 "set": process::env_var(s.name).is_some() })
                })
                .collect();
            let added = added.iter().any(|k| k == e.key);
            let mut v = json!(e);
            v["secrets"] = json!(secrets);
            v["added"] = json!(added);
            v
        })
        .collect();
    Ok(Json(out))
}

/// The setup step of a catalog entry: secret values to store, and the
/// roles that make the server available.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Setup {
    secrets: BTreeMap<String, String>,
    roles: Vec<String>,
}

/// Add a catalog entry. Everything is checked before anything is saved:
/// the secrets it may set, that a required one is set, and the roles.
async fn add_entry(
    State(web): State<Web>,
    Path(key): Path<String>,
    Json(setup): Json<Setup>,
) -> ApiResult<Value> {
    let entry = catalog::entry(&key).ok_or_else(|| not_found("catalog entry", &key))?;
    let given = |n: &str| setup.secrets.get(n).is_some_and(|v| !v.trim().is_empty());
    check_secret_names(&entry, &setup.secrets)?;
    let has = |n: &str| given(n) || process::env_var(n).is_some();
    if let Some(s) = entry.secrets.iter().find(|s| s.required && !has(s.name)) {
        return Err(unprocessable(format!(
            "{} needs the secret {}",
            entry.name, s.name
        )));
    }
    check_roles(&web, &setup.roles)?;
    let spec = cleaned(catalog::spec(&entry, &has).clean())?;
    for (name, value) in setup.secrets.iter().filter(|(n, _)| given(n)) {
        configure::set_secret(&web.svc, name, value).map_err(|e| ApiError::rejected(&e))?;
    }
    let mut web = web;
    web.reload().map_err(ApiError::from)?;
    let s = web
        .svc
        .store
        .create_mcp_server(&spec, Some(entry.key), &setup.roles)?;
    changed(&web, s).await
}

/// Refuse a secret the entry does not read.
fn check_secret_names(
    entry: &catalog::CatalogEntry,
    secrets: &BTreeMap<String, String>,
) -> Result<(), ApiError> {
    match secrets
        .keys()
        .find(|n| !entry.secrets.iter().any(|s| s.name == n.as_str()))
    {
        Some(name) => Err(unprocessable(format!(
            "{} takes no secret {name}",
            entry.name
        ))),
        None => Ok(()),
    }
}

const fn unprocessable(message: String) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}
