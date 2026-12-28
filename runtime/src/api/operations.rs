//! What is served.

use super::{Api, auth, projects, secrets, workflows};
use crate::domain::Phase;
use amaru_contracts::types::{RuntimeHealth, RuntimeHealthStatus};
use axum::{
    Json,
    extract::State,
    routing::{MethodRouter, delete, get, post, put},
};
use std::sync::Arc;

/// One operation of the contract, and what does it.
pub struct Operation {
    /// Its `operationId`.
    pub id: &'static str,
    pub path: &'static str,
    /// Whether anyone may call it: the contract gives it `security: []`.
    pub open: bool,
    pub handler: MethodRouter<Arc<Api>>,
}

/// An operation that needs a session or a token.
const fn signed_in(
    id: &'static str,
    path: &'static str,
    handler: MethodRouter<Arc<Api>>,
) -> Operation {
    Operation {
        id,
        path,
        open: false,
        handler,
    }
}

const fn open(id: &'static str, path: &'static str, handler: MethodRouter<Arc<Api>>) -> Operation {
    Operation {
        id,
        path,
        open: true,
        handler,
    }
}

pub fn all() -> Vec<Operation> {
    let mut all = access();
    all.extend(records());
    all.extend(workflow_records());
    all.extend(workflow_versions());
    all
}

fn access() -> Vec<Operation> {
    const SESSION: &str = "/auth/session";
    const TOKENS: &str = "/auth/tokens";
    let revoke = delete(auth::revoke_token);
    vec![
        open("getRuntimeHealth", "/health", get(get_health)),
        open("signIn", SESSION, post(auth::sign_in)),
        signed_in("getSession", SESSION, get(auth::get_session)),
        signed_in("signOut", SESSION, delete(auth::sign_out)),
        signed_in("listOperatorTokens", TOKENS, get(auth::list_tokens)),
        signed_in("createOperatorToken", TOKENS, post(auth::create_token)),
        signed_in("revokeOperatorToken", "/auth/tokens/{tokenId}", revoke),
    ]
}

/// Secrets, projects and the policy.
fn records() -> Vec<Operation> {
    const SECRET: &str = "/secrets/{secretName}";
    const PROJECTS: &str = "/projects";
    const PROJECT: &str = "/projects/{projectId}";
    vec![
        signed_in("listSecrets", "/secrets", get(secrets::list)),
        signed_in("setSecret", SECRET, put(secrets::set)),
        signed_in("deleteSecret", SECRET, delete(secrets::delete)),
        signed_in("getPolicy", "/policy", get(projects::get_policy)),
        signed_in("updatePolicy", "/policy", put(projects::update_policy)),
        signed_in("listProjects", PROJECTS, get(projects::list)),
        signed_in("createProject", PROJECTS, post(projects::create)),
        signed_in("getProject", PROJECT, get(projects::get)),
        signed_in("updateProject", PROJECT, put(projects::update)),
        signed_in("deleteProject", PROJECT, delete(projects::delete)),
    ]
}

/// Workflows, and which one a project gives its items.
fn workflow_records() -> Vec<Operation> {
    const MAPPINGS: &str = "/projects/{projectId}/workflow-mappings";
    const WORKFLOWS: &str = "/workflows";
    const WORKFLOW: &str = "/workflows/{workflowId}";
    vec![
        signed_in(
            "getWorkflowMappings",
            MAPPINGS,
            get(workflows::get_mappings),
        ),
        signed_in(
            "setWorkflowMappings",
            MAPPINGS,
            put(workflows::set_mappings),
        ),
        signed_in("listWorkflows", WORKFLOWS, get(workflows::list)),
        signed_in("createWorkflow", WORKFLOWS, post(workflows::create)),
        signed_in("getWorkflow", WORKFLOW, get(workflows::get)),
        signed_in("updateWorkflow", WORKFLOW, put(workflows::update)),
        signed_in("deleteWorkflow", WORKFLOW, delete(workflows::delete)),
    ]
}

fn workflow_versions() -> Vec<Operation> {
    const VERSIONS: &str = "/workflows/{workflowId}/versions";
    const VERSION: &str = "/workflows/{workflowId}/versions/{version}";
    const PUBLISH: &str = "/workflows/{workflowId}/versions/{version}/publish";
    const DRAFT: &str = "/workflows/{workflowId}/draft";
    const VALIDATE: &str = "/workflow-graphs/validate";
    vec![
        signed_in("listWorkflowVersions", VERSIONS, get(workflows::versions)),
        signed_in("getWorkflowVersion", VERSION, get(workflows::version)),
        signed_in("saveWorkflowDraft", DRAFT, put(workflows::save_draft)),
        signed_in("publishWorkflowVersion", PUBLISH, post(workflows::publish)),
        signed_in("validateWorkflowGraph", VALIDATE, post(workflows::validate)),
    ]
}

async fn get_health(State(api): State<Arc<Api>>) -> Json<RuntimeHealth> {
    let now = (api.health)();
    Json(RuntimeHealth {
        status: match now.phase {
            Phase::Starting => RuntimeHealthStatus::Starting,
            Phase::Ok => RuntimeHealthStatus::Ok,
            Phase::Stopping => RuntimeHealthStatus::Stopping,
        },
        runtime_version: env!("CARGO_PKG_VERSION").to_owned(),
        started_at: now.started_at.to_rfc3339().into(),
        uptime_seconds: i64::try_from(now.uptime.as_secs()).unwrap_or(i64::MAX),
    })
}
