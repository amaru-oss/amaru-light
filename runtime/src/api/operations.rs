//! What is served.

use super::{
    Api, access, accounts, auth, diagnostics, drivers, executions, profiles, progress, projects,
    resources, roles, secrets, setup, workflows,
};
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
    all.extend(installation());
    all.extend(records());
    all.extend(agent_records());
    all.extend(sign_in_records());
    all.extend(long_actions());
    all.extend(executions());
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

/// What Runtime is, and what it needs.
fn installation() -> Vec<Operation> {
    vec![
        signed_in("getRuntimeInfo", "/info", get(setup::info)),
        signed_in("getDiagnostics", "/diagnostics", get(diagnostics::get)),
        signed_in("getSetup", "/setup", get(setup::get)),
        signed_in("completeSetup", "/setup/complete", post(setup::complete)),
    ]
}

/// Secrets, projects and the policy.
fn records() -> Vec<Operation> {
    const SECRET: &str = "/secrets/{secretName}";
    const PROJECTS: &str = "/projects";
    const PROJECT: &str = "/projects/{projectId}";
    const CHECK: &str = "/projects/{projectId}/access-check";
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
        signed_in("checkProjectAccess", CHECK, post(access::check)),
    ]
}

/// What an agent is made of, and the profiles that put it together.
fn agent_records() -> Vec<Operation> {
    const RESOURCES: &str = "/resources";
    const RESOURCE: &str = "/resources/{resourceId}";
    const VERSIONS: &str = "/resources/{resourceId}/versions";
    const ROLES: &str = "/roles";
    const ROLE: &str = "/roles/{roleId}";
    const PROFILES: &str = "/profiles";
    const PROFILE: &str = "/profiles/{profileId}";
    vec![
        signed_in("listResources", RESOURCES, get(resources::list)),
        signed_in("createResource", RESOURCES, post(resources::create)),
        signed_in("getResource", RESOURCE, get(resources::get)),
        signed_in("updateResource", RESOURCE, put(resources::update)),
        signed_in("deleteResource", RESOURCE, delete(resources::delete)),
        signed_in("listResourceVersions", VERSIONS, get(resources::versions)),
        signed_in("listRoles", ROLES, get(roles::list)),
        signed_in("createRole", ROLES, post(roles::create)),
        signed_in("getRole", ROLE, get(roles::get)),
        signed_in("updateRole", ROLE, put(roles::update)),
        signed_in("deleteRole", ROLE, delete(roles::delete)),
        signed_in("listProfiles", PROFILES, get(profiles::list)),
        signed_in("createProfile", PROFILES, post(profiles::create)),
        signed_in("getProfile", PROFILE, get(profiles::get)),
        signed_in("updateProfile", PROFILE, put(profiles::update)),
        signed_in("deleteProfile", PROFILE, delete(profiles::delete)),
    ]
}

/// The agent CLIs, and the accounts that sign in to them.
fn sign_in_records() -> Vec<Operation> {
    const DRIVERS: &str = "/agent-drivers";
    const DRIVER: &str = "/agent-drivers/{driverId}";
    const INSTALL: &str = "/agent-drivers/{driverId}/install";
    const UNINSTALL: &str = "/agent-drivers/{driverId}/uninstall";
    const ACCOUNTS: &str = "/accounts";
    const ACCOUNT: &str = "/accounts/{accountId}";
    const SIGN_IN: &str = "/accounts/{accountId}/sign-in";
    const SIGN_OUT: &str = "/accounts/{accountId}/sign-out";
    vec![
        signed_in("listAgentDrivers", DRIVERS, get(drivers::list)),
        signed_in("createAgentDriver", DRIVERS, post(drivers::create)),
        signed_in("getAgentDriver", DRIVER, get(drivers::get)),
        signed_in("updateAgentDriver", DRIVER, put(drivers::update)),
        signed_in("deleteAgentDriver", DRIVER, delete(drivers::delete)),
        signed_in("installAgentDriver", INSTALL, post(drivers::install)),
        signed_in("uninstallAgentDriver", UNINSTALL, post(drivers::uninstall)),
        signed_in("listAccounts", ACCOUNTS, get(accounts::list)),
        signed_in("createAccount", ACCOUNTS, post(accounts::create)),
        signed_in("getAccount", ACCOUNT, get(accounts::get)),
        signed_in("updateAccount", ACCOUNT, put(accounts::update)),
        signed_in("deleteAccount", ACCOUNT, delete(accounts::delete)),
        signed_in("signInAccount", SIGN_IN, post(accounts::sign_in)),
        signed_in("signOutAccount", SIGN_OUT, post(accounts::sign_out)),
    ]
}

/// What takes a while, by its own id.
fn long_actions() -> Vec<Operation> {
    const ONE: &str = "/operations/{operationId}";
    const CANCEL: &str = "/operations/{operationId}/cancel";
    const INPUT: &str = "/operations/{operationId}/input";
    vec![
        signed_in("getOperation", ONE, get(progress::get)),
        signed_in("cancelOperation", CANCEL, post(progress::cancel)),
        signed_in("sendOperationInput", INPUT, post(progress::input)),
    ]
}

/// The runs of workflows.
fn executions() -> Vec<Operation> {
    const ALL: &str = "/executions";
    const ONE: &str = "/executions/{executionId}";
    const WORKFLOW: &str = "/executions/{executionId}/workflow";
    const CANCEL: &str = "/executions/{executionId}/cancel";
    const ATTEMPTS: &str = "/executions/{executionId}/steps/{stepId}/attempts";
    const RETRY: &str = "/executions/{executionId}/steps/{stepId}/retry";
    vec![
        signed_in("listExecutions", ALL, get(executions::list)),
        signed_in("getExecution", ONE, get(executions::get)),
        signed_in("getExecutionWorkflow", WORKFLOW, get(executions::workflow)),
        signed_in("cancelExecution", CANCEL, post(executions::cancel)),
        signed_in("listStepAttempts", ATTEMPTS, get(executions::attempts)),
        signed_in("retryStep", RETRY, post(executions::retry)),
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
