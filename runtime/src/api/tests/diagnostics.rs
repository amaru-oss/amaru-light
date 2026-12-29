//! The checks of the agent CLIs, with stand-ins for them.

use super::{
    accounts::{ACCOUNTS, DRIVERS, id_of},
    agents::done,
    installs::program,
    *,
};

/// Create a driver that finds its command in `folder`.
async fn driver(router: &Router, kind: &str, folder: &tempfile::TempDir, more: Value) -> String {
    let mut variables = json!({ "PATH": { "value": folder.path() } });
    let more = more.as_object().unwrap().clone();
    variables.as_object_mut().unwrap().extend(more);
    let new = json!({
        "idempotencyKey": kind, "name": kind, "driver": kind, "environment": variables
    });
    id_of(&done(router, "createAgentDriver", post(DRIVERS, &new)).await)
}

async fn account(router: &Router, driver: &str, name: &str) -> String {
    let new = json!({
        "idempotencyKey": name, "name": name, "driverId": driver, "method": "browser"
    });
    id_of(&done(router, "createAccount", post(ACCOUNTS, &new)).await)
}

/// Whether it is ready, and the check `of` a record.
pub async fn check(router: &Router, of: &str) -> (bool, Value) {
    let all = done(router, "getDiagnostics", read("/v1/diagnostics")).await;
    let checks = all["checks"].as_array().unwrap();
    let id = of.to_lowercase();
    let mut found = checks.iter().filter(|one| one["id"] == *id);
    let first = found
        .next()
        .unwrap_or_else(|| unreachable!("no {id}: {all}"));
    (all["ready"].as_bool().unwrap(), first.clone())
}

#[tokio::test]
async fn without_an_agent_cli_nothing_is_ready() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let (ready, agents) = check(router, "agents").await;
    assert!(!ready);
    assert_eq!(agents["status"], "failed");
    assert!(agents["detail"].as_str().unwrap().contains("add an agent"));
    assert_eq!(check(router, "engine").await.1["status"], "ok");
    assert_eq!(check(router, "database").await.1["status"], "ok");
}

#[tokio::test]
async fn a_command_that_is_not_there_is_named() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let nothing = tempfile::tempdir().unwrap();
    let driver = driver(router, "codex", &nothing, json!({})).await;
    account(router, &driver, "work").await;
    let (ready, found) = check(router, &format!("driver_{driver}")).await;
    assert!(!ready);
    assert_eq!(found["status"], "failed");
    assert!(found["detail"].as_str().unwrap().contains("no codex on"));
}

#[tokio::test]
async fn an_account_is_signed_in_when_its_cli_says_so() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    // Its account variable names a folder for each account.
    let folder = program(
        "codex",
        "test \"$*\" = 'login status' && test -e \"$CODEX_HOME/yes\"",
    );
    let folder = folder.await;
    let driver = driver(router, "codex", &folder, json!({})).await;
    let (_, alone) = check(router, &format!("driver_{driver}")).await;
    assert_eq!(alone["status"], "warning");
    assert!(alone["detail"].as_str().unwrap().contains("no account"));

    let one = account(router, &driver, "ana@example.org").await;
    let (ready, found) = check(router, &format!("account_{one}")).await;
    assert!(!ready);
    assert_eq!(found["status"], "failed");
    // A person may pass this text on.
    assert_eq!(found["label"], "Account [email hidden]");
    // Nobody signed it in, and to ask makes nothing.
    assert!(!fixture.folder.path().join("state/accounts").exists());
}

#[tokio::test]
async fn a_signed_in_account_is_fine() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", "test -e \"$CODEX_HOME/yes\"").await;
    let driver = driver(router, "codex", &folder, json!({})).await;
    let one = account(router, &driver, "work").await;
    let place = fixture.folder.path().join("state/accounts").join(&one);
    std::fs::create_dir_all(&place).unwrap();
    std::fs::write(place.join("yes"), "").unwrap();
    let (ready, found) = check(router, &format!("account_{one}")).await;
    assert!(ready);
    assert_eq!(found["status"], "ok");
}

#[tokio::test]
async fn a_cli_that_does_not_answer_is_not_signed_out() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", "kill -9 $$").await;
    let driver = driver(router, "codex", &folder, json!({})).await;
    let one = account(router, &driver, "work").await;
    let (ready, found) = check(router, &format!("account_{one}")).await;
    assert!(!ready);
    let detail = found["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("cannot tell: the agent CLI was killed"),
        "{detail}"
    );
}

/// Each says that someone is signed in once the other is asked too.
#[tokio::test]
async fn accounts_are_asked_at_the_same_time() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    // Only what the shell has itself is on its PATH.
    let script = "cd \"$CODEX_HOME/..\" && : > \"$CODEX_HOME/asked\"\n\
        for i in 0 1 2 3 4 5 6 7 8 9; do\n\
        for j in 0 1 2 3 4 5 6 7 8 9; do\n\
        set -- */asked; test $# = 2 && exit 0; /bin/sleep 0.1\n\
        done; done; exit 1";
    let folder = program("codex", script).await;
    let driver = driver(router, "codex", &folder, json!({})).await;
    let mut both = Vec::new();
    for name in ["one", "two"] {
        let id = account(router, &driver, name).await;
        let place = fixture.folder.path().join("state/accounts").join(&id);
        std::fs::create_dir_all(place).unwrap();
        both.push(format!("account_{}", id.to_lowercase()));
    }
    let all = done(router, "getDiagnostics", read("/v1/diagnostics")).await;
    let checks = all["checks"].as_array().unwrap();
    let last: Vec<_> = checks[checks.len() - 2..]
        .iter()
        .map(|one| &one["id"])
        .collect();
    assert_eq!(last, [&both[0], &both[1]]);
    assert_eq!(all["ready"], true, "{all}");
}

/// #513: the status command of Claude Code only names the cloud, and ends well.
#[tokio::test]
async fn a_cloud_is_never_taken_for_signed_in() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("claude", "echo API provider: Google Vertex AI").await;
    let switch = json!({ "CLAUDE_CODE_USE_VERTEX": { "value": "1" } });
    let driver = driver(router, "claude_code", &folder, switch).await;
    let one = account(router, &driver, "work").await;
    let all = done(router, "getDiagnostics", read("/v1/diagnostics")).await;
    let checks = all["checks"].as_array().unwrap();
    let of = |id: String| {
        let id = id.to_lowercase();
        checks.iter().find(move |one| one["id"] == *id)
    };
    let found = of(format!("driver_{driver}")).unwrap();
    assert_eq!(found["status"], "warning");
    let detail = found["detail"].as_str().unwrap();
    assert!(detail.contains("CLAUDE_CODE_USE_VERTEX"), "{detail}");
    assert_eq!(of(format!("account_{one}")), None);
}

/// What a CLI prints can have a credential.
#[tokio::test]
async fn nothing_that_a_cli_says_is_shown() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let folder = program("codex", "echo sk-SECRET; echo sk-SECRET >&2; exit 1").await;
    let key = json!({ "OPENAI_BASE_URL": { "value": "https://sk-SECRET@example.org" } });
    let driver = driver(router, "codex", &folder, key).await;
    account(router, &driver, "work").await;
    let all = done(router, "getDiagnostics", read("/v1/diagnostics")).await;
    assert!(!all.to_string().contains("sk-SECRET"), "{all}");
}
