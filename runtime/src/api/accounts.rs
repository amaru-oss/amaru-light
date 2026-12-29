//! Accounts. Each signs in with the own command of its agent CLI, which keeps
//! the credentials in a folder for this account.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    answer::{broken, text, typed},
    auth::time,
    drivers::{cli, command_of, variables},
    progress,
    request::named,
    stored,
};
use crate::domain::{
    Account, AccountEdit, AccountFolder, Input, NewAccount, OperationKind, Program, Proof, Refusal,
    Subject,
};
use amaru_agent_cli::Cli;
use amaru_contracts::types::{
    RuntimeAccount, RuntimeAccountList, RuntimeCommand, RuntimeCreateAccount, RuntimeUpdateAccount,
};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const NO_SIGN_IN: &str = "this agent CLI has no command for such a sign-in: name a secret with \
    the key in the variables of the agent driver";

const NO_SIGN_OUT: &str = "this agent CLI has no command to sign out: delete the account instead";

fn shown(account: &Account) -> Result<RuntimeAccount, Refusal> {
    typed(json!({
        "id": account.id,
        "revision": account.revision,
        "createdAt": time(account.created_at),
        "updatedAt": time(account.updated_at),
        "name": account.name,
        "driverId": account.driver,
        "method": account.method,
        "signedIn": match account.signed_in {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unknown",
        },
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
    api.operations.mark(&id).await?;
    let deleted = api.accounts.delete(&id, expected).await;
    // The account stays. Another refusal can mean that it is gone.
    if let Err(Refusal::Conflict(_) | Refusal::Changed { .. }) = &deleted {
        api.operations.unmark(&id).await?;
    }
    deleted?;
    api.operations.forget(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// How the CLI of an account signs in or out.
struct Way {
    operation: &'static str,
    arguments: &'static [&'static str],
    input: Input,
    /// What to say when the CLI has no such command.
    none: &'static str,
}

fn way(cli: &Cli, method: &str, kind: OperationKind) -> Way {
    if kind == OperationKind::SignOut {
        return Way {
            operation: "signOutAccount",
            arguments: cli.logout,
            input: Input::Nothing,
            none: NO_SIGN_OUT,
        };
    }
    let (arguments, input) = if method == "api_key" {
        (cli.key_login, Input::Secret)
    } else {
        (cli.login, Input::Lines)
    };
    Way {
        operation: "signInAccount",
        arguments,
        input,
        none: NO_SIGN_IN,
    }
}

/// Run the CLI of an account, in the folder of that account.
async fn run(
    api: &Api,
    id: &str,
    body: &Body<RuntimeCommand>,
    kind: OperationKind,
) -> Result<Response, Failure> {
    let account = api.accounts.get(id).await?;
    let driver = api.drivers.get(&account.driver).await?;
    let settings: Map<String, Value> = serde_json::from_str(&driver.settings).map_err(broken)?;
    let cli = cli(&driver.kind)?;
    let way = way(cli, &account.method, kind);
    if way.arguments.is_empty() {
        return Err(Refusal::Conflict(way.none).into());
    }
    let program = program(cli, &settings, account.id, &way, kind)?;
    let render = |one| progress::answer(&one);
    let of = Subject { kind, id };
    let command = body.command(way.operation)?;
    let started = api.operations.start(command, of, program, &render);
    Ok(stored(StatusCode::ACCEPTED, started.await?))
}

/// The command of the CLI with `arguments`.
pub(super) fn line(
    settings: &Map<String, Value>,
    cli: &'static Cli,
    arguments: &[&str],
) -> Vec<String> {
    let command = command_of(settings, cli);
    [words(&[command]), words(arguments)].concat()
}

/// Where the CLI keeps the sign-in of `account`.
pub(super) fn folder(cli: &Cli, account: String) -> AccountFolder {
    AccountFolder {
        account,
        variable: cli.account_variable.to_owned(),
        without: cli.account_without,
    }
}

fn program(
    cli: &'static Cli,
    settings: &Map<String, Value>,
    account: String,
    way: &Way,
    kind: OperationKind,
) -> Result<Program, Failure> {
    let is_proven = kind == OperationKind::SignIn && !cli.status.is_empty();
    Ok(Program {
        line: line(settings, cli, way.arguments),
        variables: variables(settings)?,
        input: way.input,
        folder: Some(folder(cli, account)),
        proof: is_proven.then(|| Proof::SignedIn {
            line: line(settings, cli, cli.status),
            signed_out: cli.signed_out,
        }),
    })
}

pub async fn sign_in(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    run(&api, &id, &body, OperationKind::SignIn).await
}

pub async fn sign_out(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    run(&api, &id, &body, OperationKind::SignOut).await
}
