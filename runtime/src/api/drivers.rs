//! Agent drivers. What the operator set is stored as the JSON of the contract.
//!
//! Runtime installs a CLI, and starts it only to sign an account in or out.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    answer::{broken, text, typed},
    auth::time,
    profiles::is_model,
    progress,
    request::invalid,
    stored,
};
use crate::domain::{
    AgentDriver, DriverSettings, Input, OperationKind, Program, Proof, Refusal, SecretName,
    Subject, Variable,
};
use amaru_agent_cli::Cli;
use amaru_contracts::types::{
    RuntimeAgentDriver, RuntimeAgentDriverList, RuntimeCommand, RuntimeCreateAgentDriver,
    RuntimeUpdateAgentDriver,
};
use amaru_support::npm;
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, sync::Arc};

/// The endings of the names of variables that hold a credential.
const CREDENTIALS: [&str; 5] = ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIALS"];

pub(super) fn cli(kind: &str) -> Result<&'static Cli, Refusal> {
    let found = amaru_agent_cli::ALL
        .into_iter()
        .find(|cli| cli.kind == kind);
    found.ok_or_else(|| Refusal::Failed(format!("there is no agent CLI {kind}").into()))
}

/// The command that starts the CLI.
pub(super) fn command_of<'a>(settings: &'a Map<String, Value>, cli: &'static Cli) -> &'a str {
    let command = settings.get("command").and_then(Value::as_str);
    command.unwrap_or(cli.name)
}

/// The variables that the operator set for the CLI.
pub(super) fn variables(
    settings: &Map<String, Value>,
) -> Result<BTreeMap<String, Variable>, Refusal> {
    let all = settings.get("environment").and_then(Value::as_object);
    let all = all.into_iter().flatten().map(|(name, variable)| {
        let secret = variable["secretRef"].as_str().map(|name| {
            let name = SecretName::new(name);
            name.ok_or_else(|| Refusal::Failed("a secret with a name that none has".into()))
        });
        let value = match secret {
            Some(name) => Variable::Secret(name?),
            None => Variable::Plain(variable["value"].as_str().unwrap_or_default().to_owned()),
        };
        Ok((name.clone(), value))
    });
    all.collect()
}

/// Whether the command of the CLI is there to start.
pub(super) fn installed(api: &Api, cli: &'static Cli, settings: &Map<String, Value>) -> bool {
    let path = settings.get("environment").map(|all| &all["PATH"]["value"]);
    (api.has_command)(command_of(settings, cli), path.and_then(Value::as_str))
}

fn shown(api: &Api, driver: &AgentDriver) -> Result<RuntimeAgentDriver, Refusal> {
    let mut shown: Map<String, Value> = serde_json::from_str(&driver.settings).map_err(broken)?;
    let installed = installed(api, cli(&driver.kind)?, &shown);
    shown.extend([
        ("id".to_owned(), json!(driver.id)),
        ("name".to_owned(), json!(driver.name)),
        ("revision".to_owned(), json!(driver.revision)),
        ("createdAt".to_owned(), json!(time(driver.created_at))),
        ("updatedAt".to_owned(), json!(time(driver.updated_at))),
        // No file declares a driver.
        ("source".to_owned(), json!("stored")),
        ("installed".to_owned(), json!(installed)),
        ("signedIn".to_owned(), json!("unknown")),
    ]);
    typed(shown.into())
}

/// Whether a variable with this name is for a credential.
pub(super) fn is_credential(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    CREDENTIALS.iter().any(|end| name.ends_with(end))
}

/// Refuse a credential where every answer would show it.
fn check_environment(environment: &Value) -> Result<(), Failure> {
    let variables = environment.as_object().into_iter().flatten();
    for (name, variable) in variables {
        if is_credential(name) && variable["secretRef"].is_null() {
            let why = format!("{name} looks like a credential: store a secret, and name it here");
            return Err(invalid(why, &format!("condition@/environment/{name}")));
        }
    }
    Ok(())
}

/// Refuse models that a profile cannot name.
fn check_models(models: &Value) -> Result<(), Failure> {
    let models = models.as_array().map_or(&[][..], Vec::as_slice);
    if models.is_empty() {
        return Err(invalid(
            "an endpoint has at least one model",
            "minItems@/endpoint/models",
        ));
    }
    let bad = |model: &Value| !is_model(model.as_str().unwrap_or_default());
    if let Some(at) = models.iter().position(bad) {
        let why = "the id of a model has only letters, digits and ._:/-[]@+, and no - at its start";
        return Err(invalid(why, &format!("pattern@/endpoint/models/{at}")));
    }
    Ok(())
}

/// Refuse an endpoint that the CLI cannot use.
fn check_endpoint(cli: &Cli, endpoint: &Value) -> Result<(), Failure> {
    if endpoint.is_null() {
        return Ok(());
    }
    if !cli.endpoint {
        let why = "only opencode takes an endpoint: set the variables of this CLI instead";
        return Err(invalid(why, "condition@/endpoint"));
    }
    let url = endpoint["url"].as_str().unwrap_or_default();
    let rest = ["https://", "http://"]
        .iter()
        .find_map(|scheme| url.strip_prefix(scheme));
    let host = rest.and_then(|rest| rest.split('/').next());
    if host.is_none_or(|host| host.is_empty() || host.contains('@')) || url.contains(['?', '#']) {
        let why = "an endpoint is an https:// or http:// URL without a user, a password or a query";
        return Err(invalid(why, "pattern@/endpoint/url"));
    }
    check_models(&endpoint["models"])
}

/// What a request sets: the CLI, and the JSON to store.
fn written(given: &impl Serialize) -> Result<(String, String), Failure> {
    let given = serde_json::to_value(given).map_err(broken)?;
    let mut settings: Map<String, Value> = typed(given)?;
    for other in ["idempotencyKey", "expectedRevision", "name"] {
        settings.remove(other);
    }
    if let Some(Value::String(command)) = settings.get_mut("command") {
        *command = command.trim().to_owned();
        if command.is_empty() {
            return Err(invalid("a command is not blank", "pattern@/command"));
        }
    }
    let none = Value::Null;
    let kind = settings.get("driver").and_then(Value::as_str);
    let kind = kind.unwrap_or_default().to_owned();
    check_environment(settings.get("environment").unwrap_or(&none))?;
    check_endpoint(cli(&kind)?, settings.get("endpoint").unwrap_or(&none))?;
    Ok((kind, text(&settings)?))
}

pub async fn list(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeAgentDriverList>, Failure> {
    let found = api.drivers.list(page.after.as_deref(), page.look_up());
    let (found, next_cursor) = page.cut(found.await?, |driver| &driver.id);
    let items = found.iter().map(|driver| shown(&api, driver));
    let items = items.collect::<Result<_, _>>()?;
    Ok(Json(RuntimeAgentDriverList { items, next_cursor }))
}

pub async fn get(
    State(api): State<Arc<Api>>,
    Id(id): Id,
) -> Result<Json<RuntimeAgentDriver>, Failure> {
    Ok(Json(shown(&api, &api.drivers.get(&id).await?)?))
}

pub async fn create(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCreateAgentDriver>,
) -> Result<Response, Failure> {
    let command = body.command("createAgentDriver")?;
    let (kind, json) = written(&body.value)?;
    let settings = DriverSettings {
        kind: &kind,
        json: &json,
    };
    let answer = |driver| text(&shown(&api, &driver)?);
    let created = api
        .drivers
        .create(command, &body.value.name, settings, &answer);
    Ok(stored(StatusCode::CREATED, created.await?))
}

pub async fn update(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeUpdateAgentDriver>,
) -> Result<Json<RuntimeAgentDriver>, Failure> {
    let (kind, json) = written(&body.value)?;
    let settings = DriverSettings {
        kind: &kind,
        json: &json,
    };
    let changed = api
        .drivers
        .update(&id, body.value.expected_revision, settings);
    Ok(Json(shown(&api, &changed.await?)?))
}

pub async fn delete(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    Revision(expected): Revision,
) -> Result<StatusCode, Failure> {
    api.drivers.delete(&id, expected).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Run npm for the CLI of a driver, with the variables of that.
async fn run(
    api: &Api,
    id: &str,
    body: &Body<RuntimeCommand>,
    kind: OperationKind,
) -> Result<Response, Failure> {
    let driver = api.drivers.get(id).await?;
    let settings: Map<String, Value> = serde_json::from_str(&driver.settings).map_err(broken)?;
    let cli = cli(&driver.kind)?;
    let leaves = command_of(&settings, cli).to_owned();
    let (command, line, proof) = if kind == OperationKind::Install {
        let command = body.command("installAgentDriver")?;
        (command, npm::install(cli.package), Proof::Command(leaves))
    } else {
        let command = body.command("uninstallAgentDriver")?;
        (command, npm::uninstall(cli.package), Proof::Gone(leaves))
    };
    let variables = variables(&settings)?;
    let program = Program {
        line,
        variables,
        input: Input::Nothing,
        folder: None,
        proof: Some(proof),
    };
    let render = |one| progress::answer(&one);
    let of = Subject { kind, id };
    let started = api.operations.start(command, of, program, &render);
    Ok(stored(StatusCode::ACCEPTED, started.await?))
}

pub async fn install(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    run(&api, &id, &body, OperationKind::Install).await
}

pub async fn uninstall(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    run(&api, &id, &body, OperationKind::Uninstall).await
}
