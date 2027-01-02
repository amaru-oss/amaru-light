//! Runtimes under `/api/runtimes`: the agent CLIs, how
//! each is installed, its version, and installing, updating and
//! uninstalling it. Signing in is the accounts' concern.

use super::{
    Web,
    api::{ApiError, ApiResult},
    config,
};
use crate::{
    configure, install,
    login::LoginView,
    settings::{AgentSettings, DriverKind},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};
use std::borrow::Cow;

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/runtimes", get(runtimes).post(config::create_runtime))
        .route(
            "/api/runtimes/{name}",
            get(runtime)
                .put(config::update_runtime)
                .delete(config::delete_runtime),
        )
        .route("/api/runtimes/{name}/rename", post(config::rename_runtime))
        .route(
            "/api/runtimes/{name}/install",
            get(install_progress).post(start_install),
        )
        .route("/api/runtimes/{name}/install/cancel", post(cancel_install))
        .route("/api/runtimes/{name}/uninstall", post(start_uninstall))
}

pub(super) fn settings<'a>(web: &'a Web, name: &str) -> Result<&'a AgentSettings, ApiError> {
    web.svc
        .settings
        .daemon
        .agents
        .get(name)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no runtime {name}")))
}

async fn runtimes(State(web): State<Web>) -> Json<Value> {
    let agents = &web.svc.settings.daemon.agents;
    let mut configured = Vec::new();
    for (name, a) in agents {
        configured.push(describe(&web, name, a).await);
    }
    let mut available = Vec::new();
    for (name, probe) in unconfigured(&web) {
        let mut view = describe(&web, name, &probe).await;
        view["package"] = json!(probe.package());
        available.push(view);
    }
    Json(json!({ "configured": configured, "available": available }))
}

/// The known CLIs without a runtime: no runtime uses their
/// driver and none has their name. They can still be installed, updated
/// and uninstalled from the page.
fn unconfigured(web: &Web) -> Vec<(&'static str, AgentSettings)> {
    let agents = &web.svc.settings.daemon.agents;
    DriverKind::ALL
        .into_iter()
        .filter(|d| !agents.values().any(|a| a.driver == *d))
        .map(|d| (d.cli().name, d))
        .filter(|(name, _)| !agents.contains_key(*name))
        .map(|(name, d)| (name, AgentSettings::bare(d, name)))
        .collect()
}

/// The CLI `name` stands for: a runtime, or a known CLI
/// without one, which can only be installed or uninstalled.
fn cli<'a>(web: &'a Web, name: &str) -> Result<Cow<'a, AgentSettings>, ApiError> {
    if let Ok(a) = settings(web, name) {
        return Ok(Cow::Borrowed(a));
    }
    unconfigured(web)
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, a)| Cow::Owned(a))
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no runtime {name}")))
}

async fn runtime(State(web): State<Web>, Path(name): Path<String>) -> ApiResult<Value> {
    let a = settings(&web, &name)?;
    Ok(Json(describe(&web, &name, a).await))
}

/// A command line as a shell takes it: a word with spaces or signs is quoted.
fn shell_line(words: &[String]) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c);
    let quoted = |word: &String| {
        if !word.is_empty() && word.chars().all(plain) {
            return word.clone();
        }
        format!("'{}'", word.replace('\'', r"'\''"))
    };
    words.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// What the page shows of one runtime.
async fn describe(web: &Web, name: &str, a: &AgentSettings) -> Value {
    let install = web.installs.get(name);
    let diagnosis = install.as_ref().and_then(|v| install::diagnose(a, v));
    let line = |cmd: Vec<String>| (!cmd.is_empty()).then(|| shell_line(&cmd));
    json!({
        "name": name,
        "driver": a.driver,
        "provider": a.driver.cli().vendor,
        "command": a.command,
        "path": install::path(a),
        "installed": install::installed(a),
        "version": install::version(a).await,
        "install_command": line(a.install_command()),
        "uninstall_command": line(a.uninstall_command()),
        "install": install,
        "diagnosis": diagnosis,
        "install_notice": a.driver.cli().notice,
        "used_by": users(web, name),
        "config": {
            "args": a.args,
            "env_names": a.env.keys().collect::<Vec<_>>(),
            "setup": a.setup,
            "instructions": a.instructions,
            "endpoint": a.endpoint,
        },
    })
}

/// The projects whose default agent runs on `name`, and the profiles that do.
fn users(web: &Web, name: &str) -> Value {
    let svc = &web.svc;
    let runs_here = |key: &str| svc.resolve(key).is_ok_and(|r| r.runtime == name);
    let projects: Vec<&str> = svc
        .settings
        .projects
        .iter()
        .filter(|p| svc.default_agent(p).is_ok_and(|k| runs_here(&k)))
        .map(|p| p.repo.as_str())
        .collect();
    // The page only misses the profile names; the runtime still shows.
    let profiles: Vec<String> = svc
        .store
        .profiles()
        .unwrap_or_else(|e| {
            crate::scheduler::log(&format!("cannot read the agent profiles: {e:#}"));
            Vec::new()
        })
        .into_iter()
        .filter(|p| p.runtime == name)
        .map(|p| p.name)
        .collect();
    json!({ "projects": projects, "profiles": profiles })
}

async fn install_progress(State(web): State<Web>, Path(name): Path<String>) -> ApiResult<Value> {
    let a = cli(&web, &name)?;
    let view = web
        .installs
        .get(&name)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no install for {name}")))?;
    Ok(Json(with_diagnosis(&a, &view)))
}

fn with_diagnosis(a: &AgentSettings, view: &LoginView) -> Value {
    json!({ "view": view, "diagnosis": install::diagnose(a, view) })
}

async fn start_install(State(web): State<Web>, Path(name): Path<String>) -> ApiResult<Value> {
    let a = cli(&web, &name)?;
    let instructions = web.svc.store.instructions(&a)?;
    let view =
        install::start(&web.installs, instructions, &name, &a).map_err(|e| start_failed(&a, &e))?;
    Ok(Json(with_diagnosis(&a, &view)))
}

/// An install command that could not start: npm missing, or turned off.
fn start_failed(a: &AgentSettings, error: &anyhow::Error) -> ApiError {
    if a.install_command().is_empty() {
        return ApiError::rejected(error);
    }
    let d = install::diagnose_start(a, error);
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        format!("{} {}", d.summary, d.hint),
    )
}

async fn start_uninstall(State(web): State<Web>, Path(name): Path<String>) -> ApiResult<Value> {
    let a = cli(&web, &name)?;
    let busy = configure::tickets_on(&web.svc, &name)?;
    if !busy.is_empty() {
        let ids: Vec<String> = busy.iter().map(|t| format!("#{}", t.id)).collect();
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "unfinished tickets run on {name}: {}; finish or cancel them first",
                ids.join(", ")
            ),
        ));
    }
    let view = install::uninstall(&web.installs, &name, &a).map_err(|e| ApiError::rejected(&e))?;
    Ok(Json(with_diagnosis(&a, &view)))
}

async fn cancel_install(State(web): State<Web>, Path(name): Path<String>) -> ApiResult<Value> {
    cli(&web, &name)?;
    web.installs
        .cancel(&name)
        .map_err(|e| ApiError::rejected(&e))?;
    install_progress(State(web), Path(name)).await
}
