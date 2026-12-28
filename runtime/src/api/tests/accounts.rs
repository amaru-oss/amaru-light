//! Agent drivers and accounts.

use super::{
    agents::{delete_at, done},
    *,
};

pub const DRIVERS: &str = "/v1/agent-drivers";
pub const ACCOUNTS: &str = "/v1/accounts";
pub const PROJECTS: &str = "/v1/projects";

pub fn id_of(made: &Value) -> String {
    made["id"].as_str().unwrap().to_owned()
}

fn driver(name: &str, kind: &str) -> Value {
    json!({ "idempotencyKey": name, "name": name, "driver": kind })
}

pub fn account(name: &str, driver: &str) -> Value {
    json!({ "idempotencyKey": name, "name": name, "driverId": driver, "method": "browser" })
}

pub async fn add_driver(router: &Router, name: &str) -> String {
    let new = post(DRIVERS, &driver(name, "claude_code"));
    id_of(&done(router, "createAgentDriver", new).await)
}

pub async fn add_project(router: &Router, name: &str) -> String {
    let new = json!({ "idempotencyKey": name, "repository": format!("me/{name}"), "settings": {} });
    id_of(&done(router, "createProject", post(PROJECTS, &new)).await)
}

/// The status and the message of a conflict.
pub async fn conflict(router: &Router, id: &str, request: Request) -> String {
    let (status, _, answer) = ask(router, id, request).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    answer["error"]["message"].as_str().unwrap().to_owned()
}

/// A driver with every field that the contract has for it.
fn whole() -> Value {
    json!({
        "idempotencyKey": "k",
        "name": "local",
        "driver": "opencode",
        "command": " claude ",
        "args": ["--verbose"],
        "environment": {
            "LANG": { "value": "C" },
            "LLM_API_KEY": { "secretRef": "LLM_API_KEY" }
        },
        "endpoint": {
            "url": "http://llm.example.org:8000/v1",
            "models": ["qwen/coder", "qwen2.5-coder@q4_k_m"],
            "credentialRef": "LLM_API_KEY",
            "providerName": "house"
        }
    })
}

#[tokio::test]
async fn nothing_of_a_driver_is_lost() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let new = whole();
    let made = done(&router, "createAgentDriver", post(DRIVERS, &new)).await;
    for key in ["name", "driver", "args", "environment", "endpoint"] {
        assert_eq!(made[key], new[key], "{key}");
    }
    assert_eq!(made["command"], "claude");
    assert_eq!(made["source"], "stored");
    assert_eq!(
        (&made["installed"], &made["signedIn"]),
        (&json!(true), &json!("unknown"))
    );
    let path = format!("{DRIVERS}/{}", id_of(&made));
    assert_eq!(done(&router, "getAgentDriver", read(&path)).await, made);
}

/// It says everything but the name: what it leaves out is gone.
#[tokio::test]
async fn a_change_of_a_driver_is_whole() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let made = done(&router, "createAgentDriver", post(DRIVERS, &whole())).await;
    let path = format!("{DRIVERS}/{}", id_of(&made));
    let change = json!({ "expectedRevision": 1, "driver": "opencode" });
    let changed = done(&router, "updateAgentDriver", put(&path, &change)).await;
    // The usual command of opencode is not there.
    assert_eq!(
        (
            &changed["name"],
            &changed["revision"],
            &changed["installed"]
        ),
        (&json!("local"), &json!(2), &json!(false))
    );
    assert!(changed["command"].is_null() && changed["endpoint"].is_null());
    conflict(&router, "updateAgentDriver", put(&path, &change)).await;
    let list = done(&router, "listAgentDrivers", read(DRIVERS)).await;
    assert_eq!(list["items"], json!([changed]));
}

/// The problem of a driver of `kind` with this endpoint.
async fn endpoint_problem(kind: &str, url: &str, models: Value) -> Value {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let mut new = driver("one", kind);
    new["endpoint"] = json!({ "url": url, "models": models });
    problems(&router, "createAgentDriver", post(DRIVERS, &new)).await
}

#[tokio::test]
async fn an_endpoint_is_one_that_can_work() {
    let fine = "https://llm.example.org/v1";
    for (kind, models, problem) in [
        ("codex", json!(["m"]), "condition@/endpoint"),
        ("opencode", json!([]), "minItems@/endpoint/models"),
        (
            "opencode",
            json!(["m", "a b"]),
            "pattern@/endpoint/models/1",
        ),
        ("opencode", json!(["-m"]), "pattern@/endpoint/models/0"),
    ] {
        let found = endpoint_problem(kind, fine, models).await;
        assert_eq!(found, json!([problem]), "{kind}");
    }
}

#[tokio::test]
async fn an_endpoint_has_a_plain_url() {
    for url in [
        "ftp://a.org",
        "https://me:key@a.org/v1",
        "https://a.org/v1?api_key=key",
        "https://a.org/v1#key",
        "https://a.org?key",
    ] {
        let found = endpoint_problem("opencode", url, json!(["m"])).await;
        assert_eq!(found, json!(["pattern@/endpoint/url"]), "{url}");
    }
}

#[tokio::test]
async fn no_answer_shows_a_credential() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let mut new = driver("one", "codex");
    new["environment"] = json!({ "Openai_Api_Key": { "value": "sk" } });
    let found = problems(&router, "createAgentDriver", post(DRIVERS, &new)).await;
    assert_eq!(found, json!(["condition@/environment/Openai_Api_Key"]));
    let path = format!("{DRIVERS}/{}", add_driver(&router, "one").await);
    let key = json!({ "GH_TOKEN": { "value": "x" } });
    let change = json!({ "expectedRevision": 1, "driver": "codex", "environment": key });
    let found = problems(&router, "updateAgentDriver", put(&path, &change)).await;
    assert_eq!(found, json!(["condition@/environment/GH_TOKEN"]));
}

#[tokio::test]
async fn a_driver_has_a_command_and_a_name_of_its_own() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let mut new = driver("one", "codex");
    new["command"] = json!(" ");
    let found = problems(&router, "createAgentDriver", post(DRIVERS, &new)).await;
    assert_eq!(found, json!(["pattern@/command"]));
    // It was not made, and its name is free, once.
    add_driver(&router, "one").await;
    let mut again = driver("one", "codex");
    again["idempotencyKey"] = json!("other");
    let why = conflict(&router, "createAgentDriver", post(DRIVERS, &again)).await;
    assert!(why.contains("name"), "{why}");
}

#[tokio::test]
async fn a_driver_with_accounts_stays_what_it_is() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let id = add_driver(&router, "claude").await;
    let path = format!("{DRIVERS}/{id}");
    let made = done(
        &router,
        "createAccount",
        post(ACCOUNTS, &account("Work", &id)),
    );
    let used = format!("{ACCOUNTS}/{}", id_of(&made.await));
    let other = json!({ "expectedRevision": 1, "driver": "codex" });
    let why = conflict(&router, "updateAgentDriver", put(&path, &other)).await;
    assert!(why.contains("accounts"), "{why}");
    let why = conflict(&router, "deleteAgentDriver", delete_at(&path, 1)).await;
    assert!(why.contains("accounts"), "{why}");
    let same = json!({ "expectedRevision": 1, "driver": "claude_code", "args": ["-v"] });
    done(&router, "updateAgentDriver", put(&path, &same)).await;
    done(&router, "deleteAccount", delete_at(&used, 1)).await;
    done(&router, "deleteAgentDriver", delete_at(&path, 2)).await;
}

#[tokio::test]
async fn an_account_names_what_is_there() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let id = add_driver(&router, "claude").await;
    let project = add_project(&router, "app").await;
    for (field, value, problem) in [
        ("name", json!(" "), "pattern@/name"),
        ("driverId", json!("0f"), "condition@/driverId"),
        (
            "projectIds",
            json!([project, "0f"]),
            "condition@/projectIds/1",
        ),
    ] {
        let mut new = account("Work", &id);
        new[field] = value;
        let found = problems(&router, "createAccount", post(ACCOUNTS, &new)).await;
        assert_eq!(found, json!([problem]));
    }
    let list = done(&router, "listAccounts", read(ACCOUNTS)).await;
    assert_eq!(list["items"], json!([]));
}

#[tokio::test]
async fn an_account_keeps_to_its_projects() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let app = add_project(&router, "app").await;
    let site = add_project(&router, "site").await;
    let mut new = account(" Work ", &add_driver(&router, "claude").await);
    new["projectIds"] = json!([site, app]);
    let made = done(&router, "createAccount", post(ACCOUNTS, &new)).await;
    assert_eq!(
        (&made["name"], &made["method"], &made["signedIn"]),
        (&json!("Work"), &json!("browser"), &json!("unknown"))
    );
    assert_eq!(made["projectIds"], json!([app, site]));
    let path = format!("{ACCOUNTS}/{}", id_of(&made));
    assert_eq!(done(&router, "getAccount", read(&path)).await, made);

    let change = async |body: Value| done(&router, "updateAccount", put(&path, &body)).await;
    let renamed = change(json!({ "expectedRevision": 1, "name": "Home" })).await;
    assert_eq!(renamed["projectIds"], json!([app, site]));
    let fewer = change(json!({ "expectedRevision": 2, "projectIds": [app] })).await;
    assert_eq!(
        (&fewer["name"], &fewer["projectIds"]),
        (&json!("Home"), &json!([app]))
    );

    // Without its last project, the account would be for any.
    let project = |id: &str| delete_at(&format!("{PROJECTS}/{id}"), 1);
    done(&router, "deleteProject", project(&site)).await;
    let why = conflict(&router, "deleteProject", project(&app)).await;
    assert!(why.contains("account"), "{why}");
    let any = change(json!({ "expectedRevision": 3, "projectIds": [] })).await;
    assert_eq!(any["projectIds"], json!([]));
    done(&router, "deleteProject", project(&app)).await;
}

#[tokio::test]
async fn an_account_changes_at_its_revision() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let new = account("Work", &add_driver(&router, "claude").await);
    let made = done(&router, "createAccount", post(ACCOUNTS, &new)).await;
    let path = format!("{ACCOUNTS}/{}", id_of(&made));
    let change = json!({ "expectedRevision": 1, "name": "Home" });
    done(&router, "updateAccount", put(&path, &change)).await;
    conflict(&router, "updateAccount", put(&path, &change)).await;
    conflict(&router, "deleteAccount", delete_at(&path, 1)).await;
    done(&router, "deleteAccount", delete_at(&path, 2)).await;
}

/// The contract and the facts have the same agent CLIs. A new kind in the
/// contract does not compile here before it has its facts.
#[test]
fn every_kind_of_the_contract_is_known() {
    use amaru_agent_cli::{ALL, BOB, CLAUDE, CODEX, OPENCODE};
    use amaru_contracts::types::RuntimeCreateAgentDriverDriver as Kind;
    for cli in ALL {
        let kind: Kind = serde_json::from_value(json!(cli.kind)).unwrap();
        let facts = match kind {
            Kind::ClaudeCode => CLAUDE,
            Kind::Codex => CODEX,
            Kind::Bob => BOB,
            Kind::Opencode => OPENCODE,
        };
        assert_eq!(facts.name, cli.name);
    }
}
