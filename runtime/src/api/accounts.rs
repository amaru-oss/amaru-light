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
    api.accounts.delete(&id, expected).await?;
    api.operations.forget(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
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
    let in_cli =
        |arguments: &[&str]| [words(&[command_of(&settings, cli)]), words(arguments)].concat();
    let proof = (!cli.status.is_empty()).then(|| Proof::SignedIn {
        line: in_cli(cli.status),
        signed_out: cli.signed_out,
    });
    let (operation, arguments, input, proof, none) = match kind {
        OperationKind::SignOut => (
            "signOutAccount",
            cli.logout,
            Input::Nothing,
            None,
            NO_SIGN_OUT,
        ),
        _ if account.method == "api_key" => (
            "signInAccount",
            cli.key_login,
            Input::Secret,
            proof,
            NO_SIGN_IN,
        ),
        _ => ("signInAccount", cli.login, Input::Lines, proof, NO_SIGN_IN),
    };
    if arguments.is_empty() {
        return Err(Refusal::Conflict(none).into());
    }
    let program = Program {
        line: in_cli(arguments),
        variables: variables(&settings)?,
        input,
        folder: Some(AccountFolder {
            account: account.id,
            variable: cli.account_variable.to_owned(),
        }),
        proof,
    };
    let render = |one| progress::answer(&one);
    let of = Subject { kind, id };
    let started = api
        .operations
        .start(body.command(operation)?, of, program, &render);
    Ok(stored(StatusCode::ACCEPTED, started.await?))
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
