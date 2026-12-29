//! What Runtime is, and its first setup.

use super::{
    Api, Body, Failure,
    answer::{stored, text, typed},
    auth::time,
    diagnostics::look_until_stopped,
    projects::max_parallel,
};
use crate::domain::{
    Diagnosis, Engine, EngineState, Refusal, Setup, SetupOutcome as Outcome, Status,
};
use amaru_contracts::types::{
    RuntimeCompleteSetup, RuntimeCompleteSetupOutcome, RuntimeInfo, RuntimeSetup,
};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde_json::{Value, json};
use std::sync::Arc;

/// The most characters of a problem in the contract, and of a version.
const PROBLEM: usize = 2000;
const VERSION: usize = 100;

pub async fn info(State(api): State<Arc<Api>>) -> Result<Json<RuntimeInfo>, Failure> {
    let engine = api.until_stopped(api.machine.engine()).await?;
    let info = json!({
        "runtimeVersion": env!("CARGO_PKG_VERSION"),
        "build": build(env!("CARGO_PKG_VERSION"), option_env!("AMARU_REVISION")),
        // A Platform manages Runtime from milestone R3 on.
        "mode": "standalone",
        "apiVersion": "v1",
        "maxParallel": max_parallel(&api).await?,
        "setupNeeded": api.setup.state().await?.is_needed(),
        "containerEngine": shown_engine(&engine),
    });
    Ok(Json(typed(info)?))
}

/// The version, and the commit when the build says it: every early-access build
/// has the same version.
fn build(version: &str, revision: Option<&str>) -> String {
    match revision.filter(|revision| !revision.is_empty()) {
        Some(revision) => format!("{version} ({})", revision.get(..7).unwrap_or(revision)),
        None => version.to_owned(),
    }
}

fn shown_engine(engine: &Engine) -> Value {
    let mut shown = json!({ "state": match engine.state {
        EngineState::Ready => "ready",
        EngineState::Missing => "missing",
        EngineState::Unsupported => "unsupported",
    } });
    if let Some(name) = engine.name {
        shown["engine"] = json!(name);
    }
    if !engine.version.is_empty() {
        shown["version"] = json!(engine.version.chars().take(VERSION).collect::<String>());
    }
    shown
}

/// The setup, with what is missing for as long as it is needed: to find that
/// out takes a few seconds.
pub async fn get(State(api): State<Arc<Api>>) -> Result<Json<RuntimeSetup>, Failure> {
    let setup = api.setup.state().await?;
    let problems = if setup.is_needed() {
        look_until_stopped(&api).await?
    } else {
        Vec::new()
    };
    Ok(Json(shown(&setup, &problems)?))
}

fn shown(setup: &Setup, all: &[Diagnosis]) -> Result<RuntimeSetup, Refusal> {
    let failed = all.iter().filter(|one| one.status == Status::Failed);
    let problems: Vec<String> = failed
        .map(|one| format!("{}: {}", one.label, one.detail))
        .map(|line| line.chars().take(PROBLEM).collect())
        .collect();
    let mut shown = json!({ "needed": setup.is_needed(), "problems": problems });
    if let Some((at, outcome)) = setup.completed {
        shown["completedAt"] = json!(time(at));
        shown["outcome"] = json!(match outcome {
            Outcome::Finished => "finished",
            Outcome::Skipped => "skipped",
        });
    } else if setup.has_projects {
        shown["outcome"] = json!("existing");
    }
    typed(shown)
}

pub async fn complete(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCompleteSetup>,
) -> Result<Response, Failure> {
    let command = body.command("completeSetup")?;
    let outcome = match body.value.outcome {
        RuntimeCompleteSetupOutcome::Finished => Outcome::Finished,
        RuntimeCompleteSetupOutcome::Skipped => Outcome::Skipped,
    };
    let answer = |setup: Setup| text(&shown(&setup, &[])?);
    let done = api.setup.complete(command, outcome, &answer).await?;
    Ok(stored(StatusCode::OK, done))
}

#[cfg(test)]
mod tests {
    use super::build;

    #[test]
    fn a_build_names_its_commit() {
        assert_eq!(build("1.0.0", None), "1.0.0");
        assert_eq!(build("1.0.0", Some("")), "1.0.0");
        assert_eq!(build("1.0.0", Some("0123456789")), "1.0.0 (0123456)");
    }
}
