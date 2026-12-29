//! What a project can reach, with stand-ins for `gh` and for Jira.

use super::{accounts::id_of, agents::done, diagnostics::check as diagnosis, installs::program, *};
use crate::adapters::forge::Forges;
use amaru_support::http::{HttpClient, Request as Call, Response as Said};

/// Answers as GitHub does through `gh`, and keeps who asked for what. The bot
/// only reads `acme/app`, and writes to its own fork.
const GH: &str = r#"echo "${GH_TOKEN:-none} $*" >> "${0%/*}/asked"
may='"permissions":{"pull":true,"triage"'
case "$*" in
  *"api user"*) body='{"login":"amaru-bot"}' ;;
  *"repos/acme/app"*) body="{\"full_name\":\"acme/app\",$may:false,\"push\":false}}" ;;
  *"repos/bot/app"*) body="{\"full_name\":\"bot/app\",$may:true,\"push\":true}}" ;;
  *) echo 'gh: Not Found (HTTP 404)' >&2; exit 1 ;;
esac
case "$*" in *--include*) printf 'HTTP/2.0 200 OK\r\n\r\n' ;; esac
echo "$body""#;

const TOKEN: &str = "ghp_a-value-that-is-easy-to-find";

/// Lets in whoever has the token, and tells everyone its version.
#[derive(Debug)]
struct Jira;

#[async_trait::async_trait]
impl HttpClient for Jira {
    async fn send(&self, call: &Call) -> anyhow::Result<Said> {
        let sent = call
            .headers
            .iter()
            .find(|(name, _)| name == "Authorization");
        let (status, body) = match sent.map(|(_, value)| value.as_str()) {
            None if call.url.ends_with("/serverInfo") => (200, r#"{"version": "9.12"}"#),
            Some("Bearer right") => (200, r#"{"name": "bot@example.org"}"#),
            _ => (401, "no"),
        };
        Ok(Said {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
        })
    }
}

pub fn forges(gh: &FilePath, secret: FindSecret) -> Forges {
    Forges {
        gh: gh.display().to_string(),
        http: Arc::new(Jira),
        secret,
    }
}

/// A fixture whose `gh` runs `script`, and the folder of that.
async fn with_gh(script: &str) -> (Fixture, tempfile::TempDir) {
    let folder = program("gh", script).await;
    let mut fixture = Fixture::new();
    fixture.gh = Some(folder.path().join("gh"));
    (fixture, folder)
}

fn asked(folder: &tempfile::TempDir) -> Vec<String> {
    let all = std::fs::read_to_string(folder.path().join("asked")).unwrap_or_default();
    all.lines().map(str::to_owned).collect()
}

async fn project(router: &Router, repository: &str, settings: &Value) -> String {
    let new = json!({
        "idempotencyKey": repository, "repository": repository, "settings": settings
    });
    id_of(&done(router, "createProject", post("/v1/projects", &new)).await)
}

async fn set(router: &Router, name: &str, value: &str) {
    let body = json!({ "value": value }).to_string();
    let set = request(&Method::PUT, &format!("/v1/secrets/{name}"), &body);
    done(router, "setSecret", set).await;
}

fn checking(project: &str, key: &str) -> Request {
    let path = format!("/v1/projects/{project}/access-check");
    post(&path, &json!({ "idempotencyKey": key }))
}

async fn check(router: &Router, project: &str, key: &str) -> Value {
    done(router, "checkProjectAccess", checking(project, key)).await
}

/// The id and the status of each check.
fn outcomes(found: &Value) -> Vec<(&str, &str)> {
    let checks = found["checks"].as_array().unwrap().iter();
    let word = |one: &'_ Value| one.as_str().unwrap().to_owned();
    let all = checks.map(|one| (word(&one["id"]), word(&one["status"])));
    all.map(|(id, status)| (&*id.leak(), &*status.leak()))
        .collect()
}

fn detail<'a>(found: &'a Value, id: &str) -> &'a str {
    let mut checks = found["checks"].as_array().unwrap().iter();
    let one = checks.find(|one| one["id"] == id).unwrap();
    one["detail"].as_str().unwrap()
}

/// Issue amaru-light#453: it is said once, with what to grant.
#[tokio::test]
async fn a_bot_that_only_reads_is_told_what_to_grant() {
    let (fixture, folder) = with_gh(GH).await;
    let router = &fixture.real().await.router;
    let id = project(router, "acme/app", &json!({ "fork": "bot/app" })).await;
    let found = check(router, &id, "k").await;
    let expected = [
        ("github_repo", "ok"),
        ("github_push", "ok"),
        ("github_rights", "warning"),
    ];
    assert_eq!(outcomes(&found), expected);
    assert_eq!(found["ready"], true);
    let why = detail(&found, "github_rights");
    assert!(why.starts_with("amaru-bot has only read access to acme/app"));
    let lacks = "adds no labels and does not ask reviewers to look again";
    assert!(why.contains(lacks), "{why}");
    assert!(why.contains("grant it triage access"), "{why}");
    assert_eq!(asked(&folder).len(), 3);
}

#[tokio::test]
async fn a_check_is_made_once_for_a_key() {
    let (fixture, folder) = with_gh(GH).await;
    let router = &fixture.real().await.router;
    let id = project(router, "bot/app", &json!({})).await;
    let first = check(router, &id, "k").await;
    let calls = asked(&folder).len();
    assert_eq!(check(router, &id, "k").await, first);
    assert_eq!(asked(&folder).len(), calls);
    check(router, &id, "l").await;
    assert_eq!(asked(&folder).len(), 2 * calls);
    let nobody = checking("0123", "m");
    let (status, ..) = ask(router, "checkProjectAccess", nobody).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_project_shows_the_check_of_its_settings() {
    let (fixture, _folder) = with_gh(GH).await;
    let router = &fixture.real().await.router;
    let id = project(router, "bot/app", &json!({})).await;
    let path = format!("/v1/projects/{id}");
    let shown = async || done(router, "getProject", read(&path)).await["access"].clone();
    assert_eq!(shown().await, Value::Null);
    let found = check(router, &id, "k").await;
    assert_eq!(shown().await, found);
    let list = done(router, "listProjects", read("/v1/projects")).await;
    assert_eq!(list["items"][0]["access"], found);
    // It says nothing about other settings.
    let body = json!({ "expectedRevision": 1, "settings": { "fork": "acme/app" } });
    let change = request(&Method::PUT, &path, &body.to_string());
    done(router, "updateProject", change).await;
    assert_eq!(shown().await, Value::Null);
}

#[tokio::test]
async fn a_repository_that_cannot_be_seen_is_not_ready() {
    let (fixture, _folder) = with_gh(GH).await;
    let router = &fixture.real().await.router;
    let settings = json!({ "tracker": { "kind": "github", "repository": "acme/none" } });
    let id = project(router, "bot/app", &settings).await;
    let found = check(router, &id, "k").await;
    assert_eq!(found["ready"], false);
    let why = detail(&found, "github_issues");
    assert!(why.starts_with("acme/none not found"), "{why}");
}

#[tokio::test]
async fn the_token_is_the_secret_when_there_is_one() {
    let (fixture, folder) = with_gh(GH).await;
    let started = fixture.real().await;
    let router = &started.router;
    let id = project(router, "bot/app", &json!({})).await;
    check(router, &id, "k").await;
    set(router, "GH_TOKEN", TOKEN).await;
    let found = check(router, &id, "l").await;
    let (before, after) = (&asked(&folder)[0], &asked(&folder)[1]);
    assert!(!before.starts_with(TOKEN), "{before}");
    assert!(after.starts_with(TOKEN), "{after}");
    assert!(!found.to_string().contains(TOKEN));
}

#[tokio::test]
async fn another_login_than_that_of_the_policy_is_a_warning() {
    let (fixture, _folder) = with_gh(GH).await;
    let router = &fixture.real().await.router;
    let id = project(router, "bot/app", &json!({})).await;
    let body = json!({ "expectedRevision": 1, "policy": { "botLogin": "someone" } });
    let policy = request(&Method::PUT, "/v1/policy", &body.to_string());
    done(router, "updatePolicy", policy).await;
    let found = check(router, &id, "k").await;
    let why = detail(&found, "github_bot");
    assert!(why.contains("acts as amaru-bot"), "{why}");
    assert!(outcomes(&found).contains(&("github_bot", "warning")));
}

#[tokio::test]
async fn jira_takes_the_secret_that_the_project_names() {
    let (fixture, _folder) = with_gh(GH).await;
    let router = &fixture.real().await.router;
    let tracker = json!({
        "kind": "jira", "url": "https://jira.example.org", "projectKey": "APP",
        "credentialRef": "TRACKER"
    });
    let id = project(router, "bot/app", &json!({ "tracker": tracker })).await;
    let without = check(router, &id, "k").await;
    assert!(outcomes(&without).contains(&("jira", "warning")));
    assert!(detail(&without, "jira").starts_with("there is no secret TRACKER"));
    set(router, "TRACKER", "wrong").await;
    let refused = check(router, &id, "l").await;
    assert_eq!(refused["ready"], false);
    set(router, "TRACKER", "right").await;
    let found = check(router, &id, "m").await;
    assert!(outcomes(&found).contains(&("jira", "ok")));
    let said = detail(&found, "jira");
    assert_eq!(said, "signed in as [email hidden] comments on");
}

#[tokio::test]
async fn without_a_sign_in_to_github_runtime_is_not_ready() {
    let (fixture, _folder) = with_gh(GH).await;
    let (_, found) = diagnosis(&fixture.real().await.router, "forge").await;
    assert_eq!(found["status"], "ok");
    let refuses = "echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4";
    let (fixture, _folder) = with_gh(refuses).await;
    let (ready, found) = diagnosis(&fixture.real().await.router, "forge").await;
    assert!(!ready);
    assert_eq!(found["status"], "failed");
    let why = found["detail"].as_str().unwrap();
    assert!(why.contains("set the secret GH_TOKEN"), "{why}");
}
