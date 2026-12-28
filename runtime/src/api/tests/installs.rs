//! Installing an agent CLI, with a stand-in for npm.

use super::{
    accounts::{DRIVERS, conflict, id_of},
    agents::{delete_at, done},
    *,
};
use std::fs;

/// A folder with a program `name` that runs `script`. A process of its own
/// writes it: written here, a program that another test starts meanwhile could
/// hold it open, and running it would fail with "Text file busy".
pub async fn program(name: &str, script: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(name);
    let mut write = tokio::process::Command::new("sh");
    write.args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"]);
    let write = write.arg(file).arg(format!("#!/bin/sh\n{script}\n"));
    assert!(write.status().await.unwrap().success());
    folder
}

async fn npm(script: &str) -> tempfile::TempDir {
    program("npm", script).await
}

/// Puts the CLI next to itself, or takes it away.
const INSTALLS: &str = r#"echo "$@"; cd "${0%/*}"; echo $1 >> ran
if [ $1 = install ]; then cp npm codex; else rm codex; fi"#;

/// A driver that finds its programs in `folder`.
async fn driver(router: &Router, folder: &tempfile::TempDir) -> String {
    let path = format!("{}:/usr/bin:/bin", folder.path().display());
    let new = json!({
        "idempotencyKey": path,
        "name": "codex",
        "driver": "codex",
        "environment": {
            "PATH": { "value": path },
            "NPM_TOKEN": { "secretRef": "REGISTRY" }
        }
    });
    id_of(&done(router, "createAgentDriver", post(DRIVERS, &new)).await)
}

async fn set_secret(router: &Router) {
    let secret = put("/v1/secrets/REGISTRY", &json!({ "value": "hunter2" }));
    done(router, "setSecret", secret).await;
}

pub fn command(path: &str, key: &str) -> Request {
    post(path, &json!({ "idempotencyKey": key }))
}

fn install(driver: &str, key: &str) -> Request {
    command(&format!("{DRIVERS}/{driver}/install"), key)
}

/// Start an operation, and return its path.
pub async fn start(router: &Router, id: &str, request: Request) -> String {
    let (status, _, answer) = ask(router, id, request).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{answer}");
    assert_eq!(answer["state"], "running");
    format!("/v1/operations/{}", answer["operationId"].as_str().unwrap())
}

/// Read an operation until `there` says so.
pub async fn until(router: &Router, path: &str, there: impl Fn(&Value) -> bool) -> Value {
    let read = async {
        loop {
            let now = done(router, "getOperation", read(path)).await;
            if there(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let found = tokio::time::timeout(Duration::from_secs(20), read).await;
    found.expect("it did not get there")
}

pub async fn ended(router: &Router, path: &str) -> Value {
    until(router, path, |now| now["state"] != "running").await
}

#[tokio::test]
async fn a_driver_is_installed_and_uninstalled() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let folder = npm(INSTALLS).await;
    set_secret(&router).await;
    let driver = &driver(&router, &folder).await;
    let shown = format!("{DRIVERS}/{driver}");
    let before = done(&router, "getAgentDriver", read(&shown)).await;
    assert_eq!(before["installed"], false);

    let operation = start(&router, "installAgentDriver", install(driver, "k")).await;
    let end = ended(&router, &operation).await;
    assert_eq!(end["state"], "succeeded");
    assert_eq!(end["kind"], "driver_install");
    let said = "install --global --no-audit --no-fund @openai/codex\n";
    assert_eq!(end["output"], said);
    let after = done(&router, "getAgentDriver", read(&shown)).await;
    assert_eq!(after["installed"], true);
    // The first answer again, and nothing starts.
    let again = start(&router, "installAgentDriver", install(driver, "k")).await;
    assert_eq!(again, operation);

    let uninstall = command(&format!("{shown}/uninstall"), "k");
    let operation = start(&router, "uninstallAgentDriver", uninstall).await;
    let end = ended(&router, &operation).await;
    assert_eq!(end["output"], "uninstall --global @openai/codex\n");
    assert_eq!(end["state"], "succeeded");
    assert_eq!(end["kind"], "driver_uninstall");
    let ran = fs::read_to_string(folder.path().join("ran")).unwrap();
    assert_eq!(ran, "install\nuninstall\n");
    let gone = done(&router, "getAgentDriver", read(&shown)).await;
    assert_eq!(gone["installed"], false);
}

/// npm ends well when it did not install the CLI.
#[tokio::test]
async fn an_uninstall_says_when_the_cli_is_still_there() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let folder = npm("cd ${0%/*}; cp npm codex").await;
    set_secret(&router).await;
    let driver = driver(&router, &folder).await;
    let uninstall = command(&format!("{DRIVERS}/{driver}/uninstall"), "k");
    let operation = start(&router, "uninstallAgentDriver", uninstall).await;
    let end = ended(&router, &operation).await;
    assert_eq!(end["error"]["code"], "still_on_path");
    let message = end["error"]["message"].as_str().unwrap();
    let place = folder.path().join("codex").display().to_string();
    assert!(message.contains(&place), "{message}");
}

#[tokio::test]
async fn a_failure_says_why() {
    let cases = [
        ("exit 3", "command_failed", "failed with exit code 3"),
        ("exit 0", "not_on_path", "no codex on the PATH"),
    ];
    for (script, code, why) in cases {
        let fixture = Fixture::new();
        let router = fixture.real().await.router;
        let folder = npm(script).await;
        set_secret(&router).await;
        let driver = driver(&router, &folder).await;
        let operation = start(&router, "installAgentDriver", install(&driver, "k")).await;
        let end = ended(&router, &operation).await;
        assert_eq!(
            (&end["state"], &end["error"]["code"]),
            (&json!("failed"), &json!(code))
        );
        let message = end["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{message}");
    }
}

/// Not one that is set, and also not one that is not.
#[tokio::test]
async fn no_answer_has_a_secret() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let folder = npm("echo token $NPM_TOKEN; exit 1").await;
    let driver = driver(&router, &folder).await;
    let operation = start(&router, "installAgentDriver", install(&driver, "a")).await;
    let end = ended(&router, &operation).await;
    assert_eq!(end["error"]["code"], "not_started");
    assert_eq!(end["error"]["message"], "there is no secret REGISTRY");

    set_secret(&router).await;
    let operation = start(&router, "installAgentDriver", install(&driver, "b")).await;
    let end = ended(&router, &operation).await;
    assert_eq!(end["output"], "token [key hidden]\n");
    // Nor when the program is not there.
    fs::remove_file(folder.path().join("npm")).unwrap();
    let missing = json!({
        "expectedRevision": 1,
        "driver": "codex",
        "environment": {
            "PATH": { "value": "/nowhere" },
            "NPM_TOKEN": { "secretRef": "REGISTRY" }
        }
    });
    let path = format!("{DRIVERS}/{driver}");
    done(&router, "updateAgentDriver", put(&path, &missing)).await;
    let operation = start(&router, "installAgentDriver", install(&driver, "c")).await;
    let end = ended(&router, &operation).await;
    assert_eq!(end["error"]["code"], "not_started");
    assert!(!end.to_string().contains("hunter2"), "{end}");
}

#[tokio::test]
async fn an_install_can_be_cancelled() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let folder = npm("echo begun; sleep 60").await;
    set_secret(&router).await;
    let driver = &driver(&router, &folder).await;
    let operation = &start(&router, "installAgentDriver", install(driver, "k")).await;
    // What it said so far.
    until(&router, operation, |now| now["output"] == "begun\n").await;
    let other = conflict(&router, "installAgentDriver", install(driver, "l")).await;
    assert!(other.starts_with("another operation runs"), "{other}");
    let shown = format!("{DRIVERS}/{driver}");
    let delete = conflict(&router, "deleteAgentDriver", delete_at(&shown, 1)).await;
    assert!(delete.starts_with("an operation runs"), "{delete}");

    let cancel = || command(&format!("{operation}/cancel"), "k");
    start(&router, "cancelOperation", cancel()).await;
    let end = ended(&router, operation).await;
    assert_eq!(
        (&end["state"], &end["output"]),
        (&json!("cancelled"), &json!("begun\n"))
    );
    assert_eq!(end["error"], Value::Null);
    let late = command(&format!("{operation}/cancel"), "late");
    let late = conflict(&router, "cancelOperation", late).await;
    assert_eq!(late, "this operation has ended");
    start(&router, "cancelOperation", cancel()).await;
}

#[tokio::test]
async fn an_operation_that_is_not_there_is_not_found() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    for id in ["01ARYZ6S41TSV4RRFFQ69G5FAV", "%00", "a-b"] {
        let (status, _, answer) = ask(
            &router,
            "getOperation",
            read(&format!("/v1/operations/{id}")),
        )
        .await;
        assert_eq!(
            (status, code(&answer)),
            (StatusCode::NOT_FOUND, "not_found"),
            "{id}"
        );
    }
    let (status, _, _) = ask(&router, "installAgentDriver", install("00", "k")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
