//! Signing accounts in and out, with a stand-in for an agent CLI.

use super::{
    accounts::{ACCOUNTS, DRIVERS, conflict, id_of},
    agents::{delete_at, done},
    installs::{command, ended, program, start, until},
    *,
};
use crate::adapters::programs::Folders;
use std::{fs, os::unix::fs::PermissionsExt as _, path::PathBuf};

/// Codex: the code `good-code` signs in, and so does any key.
const CODEX: &str = r#"
auth="$CODEX_HOME/auth"
case "$*" in
  "login --device-auth")
    echo open the page
    read code
    echo "got $code"
    if [ "$code" = good-code ]; then echo yes > "$auth"; fi ;;
  "login --with-api-key") cat > "$auth"; echo "key $(cat "$auth")" ;;
  "login status") test -s "$auth" ;;
  logout) rm "$auth" ;;
esac"#;

async fn driver(router: &Router, kind: &str, folder: &tempfile::TempDir) -> String {
    let path = format!("{}:/usr/bin:/bin", folder.path().display());
    let new = json!({
        "idempotencyKey": kind,
        "name": kind,
        "driver": kind,
        "environment": { "PATH": { "value": path }, "CODEX_HOME": { "value": "/nowhere" },
                         "XDG_DATA_HOME": { "value": "/shared" } }
    });
    id_of(&done(router, "createAgentDriver", post(DRIVERS, &new)).await)
}

/// The path of a new account.
async fn account(router: &Router, driver: &str, name: &str, method: &str) -> String {
    let new = json!({
        "idempotencyKey": name, "name": name, "driverId": driver, "method": method
    });
    let made = done(router, "createAccount", post(ACCOUNTS, &new)).await;
    format!("{ACCOUNTS}/{}", id_of(&made))
}

async fn sign_in(router: &Router, account: &str, key: &str) -> String {
    let sign_in = command(&format!("{account}/sign-in"), key);
    start(router, "signInAccount", sign_in).await
}

fn input(operation: &str, text: &str) -> Request {
    post(&format!("{operation}/input"), &json!({ "text": text }))
}

async fn is_signed_in(router: &Router, account: &str) -> Value {
    done(router, "getAccount", read(account)).await["signedIn"].clone()
}

/// What the stand-in keeps for an account.
fn auth(fixture: &Fixture, account: &str) -> PathBuf {
    let id = account.rsplit('/').next().unwrap();
    let accounts = fixture.folder.path().join("state/accounts");
    accounts.join(id).join("auth")
}

#[tokio::test]
async fn an_account_signs_in_with_a_code() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", CODEX).await;
    let driver = driver(router, "codex", &folder).await;
    let work = &account(router, &driver, "work", "browser").await;
    let home = &account(router, &driver, "home", "browser").await;

    let operation = &sign_in(router, work, "k").await;
    let asks = until(router, operation, |now| now["output"] == "open the page\n").await;
    assert_eq!(asks["awaitingInput"], true);
    done(
        router,
        "sendOperationInput",
        input(operation, "good-code\r\n"),
    )
    .await;
    let end = ended(router, operation).await;
    assert_eq!(end["state"], "succeeded");
    assert_eq!(end["kind"], "account_sign_in");
    assert_eq!(end["awaitingInput"], false);
    // The code is stored nowhere.
    assert_eq!(end["output"], "open the page\ngot [key hidden]\n");
    assert_eq!(is_signed_in(router, work).await, "yes");
    assert_eq!(is_signed_in(router, home).await, "unknown");
    let auth = auth(&fixture, work);
    let mode = fs::metadata(auth.parent().unwrap()).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o700);
    assert!(auth.exists());
}

#[tokio::test]
async fn an_account_signs_out() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", CODEX).await;
    let driver = driver(router, "codex", &folder).await;
    let work = &account(router, &driver, "work", "browser").await;
    let operation = &sign_in(router, work, "k").await;
    done(router, "sendOperationInput", input(operation, "good-code")).await;
    ended(router, operation).await;
    let auth = auth(&fixture, work);
    assert!(auth.exists());

    let out = command(&format!("{work}/sign-out"), "k");
    let operation = start(router, "signOutAccount", out).await;
    let end = ended(router, &operation).await;
    assert_eq!(
        (&end["state"], &end["kind"]),
        (&json!("succeeded"), &json!("account_sign_out"))
    );
    assert_eq!(is_signed_in(router, work).await, "no");
    assert!(!auth.exists());
}

#[tokio::test]
async fn an_account_signs_in_with_a_key_that_nobody_sees() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", CODEX).await;
    let driver = driver(router, "codex", &folder).await;
    let account = &account(router, &driver, "work", "api_key").await;
    let operation = &sign_in(router, account, "k").await;
    done(router, "sendOperationInput", input(operation, "k-1")).await;
    let end = ended(router, operation).await;
    assert_eq!(
        (&end["state"], &end["output"]),
        (&json!("succeeded"), &json!("key [key hidden]\n"))
    );
    let auth = auth(&fixture, account);
    assert_eq!(fs::read_to_string(&auth).unwrap(), "k-1\n");
    // The sign-in goes with the account.
    done(router, "deleteAccount", delete_at(account, 1)).await;
    assert!(!auth.parent().unwrap().exists());
}

/// The CLI ends well with a wrong code.
#[tokio::test]
async fn a_sign_in_is_checked() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", CODEX).await;
    let driver = driver(router, "codex", &folder).await;
    let account = &account(router, &driver, "work", "browser").await;
    let operation = &sign_in(router, account, "k").await;
    done(router, "sendOperationInput", input(operation, "bad")).await;
    let end = ended(router, operation).await;
    assert_eq!(
        (&end["state"], &end["error"]["code"]),
        (&json!("failed"), &json!("not_signed_in"))
    );
    assert_eq!(is_signed_in(router, account).await, "unknown");
}

/// `OpenCode` ends well also when nobody is signed in.
#[tokio::test]
async fn a_cli_can_say_that_nobody_is_signed_in() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    // It would follow this variable before its HOME.
    let says = r#"test -z "$XDG_DATA_HOME" || exit 1
if [ "$2" = list ]; then echo "$HOME/said" >&2; cat "$HOME/said"; fi"#;
    let folder = program("opencode", says).await;
    let driver = driver(router, "opencode", &folder).await;
    let account = &account(router, &driver, "work", "browser").await;
    let said = auth(&fixture, account).with_file_name("said");
    fs::create_dir_all(said.parent().unwrap()).unwrap();
    for (text, state) in [
        ("No authenticated integrations", "failed"),
        ("opencode", "succeeded"),
    ] {
        fs::write(&said, text).unwrap();
        let operation = &sign_in(router, account, text).await;
        assert_eq!(ended(router, operation).await["state"], state, "{text}");
    }
}

#[tokio::test]
async fn what_an_agent_cli_cannot_do_is_refused() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", CODEX).await;
    let claude = &driver(router, "claude_code", &folder).await;
    let bob = &driver(router, "bob", &folder).await;
    let key = account(router, claude, "key", "api_key").await;
    let bob = account(router, bob, "bob", "browser").await;
    for (account, id, path, why) in [
        (&key, "signInAccount", "sign-in", "no command for such"),
        (&bob, "signInAccount", "sign-in", "no command for such"),
        (&bob, "signOutAccount", "sign-out", "no command to sign out"),
    ] {
        let request = command(&format!("{account}/{path}"), "k");
        let found = conflict(router, id, request).await;
        assert!(found.contains(why), "{found}");
    }
    let nobody = command(&format!("{ACCOUNTS}/00/sign-in"), "k");
    let (status, _, _) = ask(router, "signInAccount", nobody).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// The folder has the credential, so it must not stay behind.
#[tokio::test]
async fn a_folder_that_cannot_be_deleted_goes_at_the_next_start() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let router = &started.router;
    let folder = program("codex", CODEX).await;
    let driver = driver(router, "codex", &folder).await;
    let account = &account(router, &driver, "work", "api_key").await;
    let operation = &sign_in(router, account, "k").await;
    done(router, "sendOperationInput", input(operation, "k-1")).await;
    ended(router, operation).await;
    let auth = auth(&fixture, account);
    let place = auth.parent().unwrap();
    let away = place.with_extension("away");
    fs::rename(place, &away).unwrap();
    fs::write(place, "a file, which is not deleted like a folder").unwrap();
    let (status, _, _) = ask(router, "deleteAccount", delete_at(account, 1)).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    fs::remove_file(place).unwrap();
    fs::rename(&away, place).unwrap();
    assert!(auth.exists());

    let accounts = place.parent().unwrap();
    let folders = Folders::new(accounts.to_owned());
    let problems = folders.forget_marked(&started.database).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(fs::read_dir(accounts).unwrap().count(), 0);
}

/// Such as an account that was busy, or one of another database.
#[tokio::test]
async fn only_what_was_to_be_deleted_goes() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let router = &started.router;
    let folder = program("codex", CODEX).await;
    let driver = driver(router, "codex", &folder).await;
    let account = &account(router, &driver, "work", "api_key").await;
    let operation = &sign_in(router, account, "k").await;
    done(router, "sendOperationInput", input(operation, "k-1")).await;
    ended(router, operation).await;
    let auth = auth(&fixture, account);
    let accounts = auth.parent().unwrap().parent().unwrap();
    let other = accounts.join("01ARYZ6S41TSV4RRFFQ69G5FAV");
    fs::create_dir(&other).unwrap();
    // At a wrong revision.
    let refused = ask(router, "deleteAccount", delete_at(account, 9)).await;
    assert!(refused.0.is_client_error());
    // A mark that stays would delete the folder at a start with another database.
    assert_eq!(fs::read_dir(accounts).unwrap().count(), 2);
    // As after a kill between the mark and the deletion.
    fs::write(auth.parent().unwrap().with_extension("deleted"), "").unwrap();
    let folders = Folders::new(accounts.to_owned());
    let problems = folders.forget_marked(&started.database).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
    assert!(auth.exists() && other.exists());
    assert_eq!(fs::read_dir(accounts).unwrap().count(), 2);
}

#[tokio::test]
async fn input_is_only_for_a_program_that_takes_it() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", CODEX).await;
    let driver = driver(router, "codex", &folder).await;
    let account = &account(router, &driver, "work", "browser").await;
    let operation = &sign_in(router, account, "k").await;
    let two = input(operation, "one\ntwo");
    let found = problems(router, "sendOperationInput", two).await;
    assert_eq!(found, json!(["pattern@/text"]));
    let busy = conflict(router, "deleteAccount", delete_at(account, 1)).await;
    assert!(busy.starts_with("an operation runs"), "{busy}");
    let mark = auth(&fixture, account)
        .parent()
        .unwrap()
        .with_extension("deleted");
    assert!(!mark.exists());
    done(router, "sendOperationInput", input(operation, "good-code")).await;
    ended(router, operation).await;
    let late = conflict(router, "sendOperationInput", input(operation, "x")).await;
    assert_eq!(late, "this operation takes no input");
    let nobody = input("/v1/operations/01ARYZ6S41TSV4RRFFQ69G5FAV", "x");
    let (status, _, _) = ask(router, "sendOperationInput", nobody).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
