//! The checks of what Runtime needs: the machine, GitHub, and the agent CLIs with
//! their accounts.

use super::{
    Api, Failure, accounts,
    answer::{broken, typed},
    auth::time,
    drivers::{cli, command_of, installed, is_credential, variables},
};
use crate::domain::{
    Account, AgentDriver, Answer, Diagnosis, Input, Program, Refusal, Status, is_ready,
};
use amaru_agent_cli::Cli;
use amaru_contracts::types::RuntimeDiagnostics;
use amaru_support::without_emails;
use axum::{Json, extract::State};
use chrono::Utc;
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use serde_json::{Map, Value, json};
use std::{env, sync::Arc};

/// The most characters of a label and of a detail in the contract.
const LABEL: usize = 200;
const DETAIL: usize = 2000;

/// How many agent CLIs are asked at the same time.
const AT_ONCE: usize = 4;

pub async fn get(State(api): State<Arc<Api>>) -> Result<Json<RuntimeDiagnostics>, Failure> {
    Ok(Json(report(&look_until_stopped(&api).await?)?))
}

/// Checks that were made now, as the contract has them.
pub(super) fn report(all: &[Diagnosis]) -> Result<RuntimeDiagnostics, Refusal> {
    let shown: Vec<Value> = all.iter().map(shown).collect();
    typed(json!({
        "ready": is_ready(all),
        "checkedAt": time(Utc::now()),
        "checks": shown,
    }))
}

fn shown(one: &Diagnosis) -> Value {
    let cut = |text: &str, most| text.chars().take(most).collect::<String>();
    json!({
        "id": one.id,
        "label": cut(&one.label, LABEL),
        "status": match one.status {
            Status::Ok => "ok",
            Status::Warning => "warning",
            Status::Failed => "failed",
            Status::Off => "off",
        },
        "detail": cut(&one.detail, DETAIL),
    })
}

pub(super) async fn look_until_stopped(api: &Api) -> Result<Vec<Diagnosis>, Refusal> {
    api.until_stopped(look(api)).await
}

/// Make every check. This takes a few seconds.
pub async fn look(api: &Api) -> Result<Vec<Diagnosis>, Refusal> {
    let (machine, forge) = tokio::join!(api.machine.look(), api.forge.signed_in());
    let mut all = machine?;
    all.push(forge?);
    // The store answers now, so it works.
    let drivers = api.drivers.list(None, usize::from(u16::MAX)).await?;
    let accounts = api.accounts.list(None, usize::from(u16::MAX)).await?;
    all.push(Diagnosis::new(
        "database",
        "Database",
        Status::Ok,
        "it answers",
    ));
    if drivers.is_empty() {
        let why = "there is none, so nothing can do the work: add an agent driver";
        all.push(Diagnosis::new("agents", "Agent CLIs", Status::Failed, why));
    }
    // One slow agent CLI does not hold up the others.
    let mut of_agents = Vec::new();
    for driver in &drivers {
        let of_driver = accounts.iter().filter(|one| one.driver == driver.id);
        of_agents.extend(agent(api, driver, of_driver.collect())?);
    }
    let of_agents = stream::iter(of_agents).buffered(AT_ONCE);
    all.extend(of_agents.try_collect::<Vec<_>>().await?);
    Ok(all)
}

/// The checks of an agent CLI: whether it is there, and who is signed in.
fn agent<'a>(
    api: &'a Api,
    driver: &AgentDriver,
    accounts: Vec<&'a Account>,
) -> Result<Vec<Answer<'a, Diagnosis>>, Refusal> {
    let settings: Map<String, Value> = serde_json::from_str(&driver.settings).map_err(broken)?;
    let cli = cli(&driver.kind)?;
    let (status, detail) = if installed(api, cli, &settings) {
        signing_in(cli, &settings, accounts.is_empty())
    } else {
        let command = command_of(&settings, cli);
        let why = format!("there is no {command} on its PATH: install it, or set its command");
        (Status::Failed, why)
    };
    let id = format!("driver_{}", driver.id.to_lowercase());
    let label = format!("Agent driver {}", without_emails(&driver.name));
    let found = Diagnosis::new(&id, &label, status, detail);
    let mut all: Vec<Answer<'a, Diagnosis>> = vec![Box::pin(async { Ok(found) })];
    if status == Status::Failed || cloud(cli, &settings).is_some() {
        return Ok(all);
    }
    for one in accounts {
        let settings = settings.clone();
        all.push(Box::pin(account(api, cli, settings, one)));
    }
    Ok(all)
}

/// How an agent CLI that is installed gets its credentials.
fn signing_in(
    cli: &'static Cli,
    settings: &Map<String, Value>,
    is_alone: bool,
) -> (Status, String) {
    let command = command_of(settings, cli);
    if let Some(switch) = cloud(cli, settings) {
        // Its own status command only names the cloud, and ends well also
        // without any credential.
        let why = format!(
            "{command} is there. {switch} is set, so it signs in to a cloud, and Runtime cannot \
             tell whether the credentials for that work: run {command} by hand to find out"
        );
        return (Status::Warning, why);
    }
    let of_its_own = settings.get("environment").and_then(Value::as_object);
    let has_key = of_its_own.is_some_and(|all| all.keys().any(|name| is_credential(name)));
    if is_alone && !has_key {
        let why = format!("{command} is there, and has no account: add one, and sign it in");
        return (Status::Warning, why);
    }
    (Status::Ok, format!("{command} is there"))
}

/// The variable that makes the CLI use a cloud, set for it or for Runtime.
fn cloud(cli: &Cli, settings: &Map<String, Value>) -> Option<&'static str> {
    let is_on = |value: &str| {
        let value = value.trim().to_ascii_lowercase();
        ["1", "true", "yes", "on"].contains(&value.as_str())
    };
    let own = settings.get("environment");
    let is_set = |name: &str| match own.and_then(|all| all.get(name)) {
        // The value of a secret is not read for this.
        Some(given) => given["value"].as_str().is_none_or(is_on),
        None => env::var(name).is_ok_and(|value| is_on(&value)),
    };
    cli.cloud.iter().find(|name| is_set(name)).copied()
}

async fn account(
    api: &Api,
    cli: &'static Cli,
    settings: Map<String, Value>,
    account: &Account,
) -> Result<Diagnosis, Refusal> {
    let (status, detail) = if cli.status.is_empty() {
        let why = format!("{} has no command that tells who is signed in", cli.vendor);
        (Status::Off, why)
    } else {
        let program = Program {
            line: accounts::line(&settings, cli, cli.status),
            variables: variables(&settings)?,
            input: Input::Nothing,
            folder: Some(accounts::folder(cli, account.id.clone())),
            proof: None,
        };
        match api.operations.is_signed_in(program, cli.signed_out).await {
            Ok(true) => (Status::Ok, "signed in".to_owned()),
            Ok(false) => (
                Status::Failed,
                "nobody is signed in: sign this account in".to_owned(),
            ),
            Err(Refusal::Failed(why)) => (Status::Failed, format!("cannot tell: {why:#}")),
            Err(other) => return Err(other),
        }
    };
    let id = format!("account_{}", account.id.to_lowercase());
    let label = format!("Account {}", without_emails(&account.name));
    Ok(Diagnosis::new(&id, &label, status, detail))
}
