use super::*;
use crate::{
    forge::{NotAnIssue, TicketSource, jira::Auth},
    settings::ProjectSettings,
};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::{Value, json};

const GITHUB: &str = "repo: me/app\nagent: claude\n";
const EXTERNAL: &str = "repo: me/app\nagent: claude\ntickets_from: Org/Lib\n";
const JIRA: &str =
    "repo: me/app\nagent: claude\njira: {url: 'https://jira.example.org/', project: APP}\n";

const JIRA_NO_TOKEN: &str = "repo: me/app\nagent: claude\njira: {url: 'https://jira.example.org/', project: APP, token_env: AMARU_TEST_NO_SUCH_TOKEN}\n";

fn project(yaml: &str) -> ProjectSettings {
    serde_yaml::from_str(yaml).unwrap()
}

#[test]
fn a_projects_own_issues() {
    let project = project(GITHUB);
    let own = project.provider();
    assert_eq!(own.kind(), Kind::GitHub);
    assert_eq!(own.issue(7), IssueRef::GitHub(7));
    assert_eq!(project.issue_name(7), "me/app#7");
    assert_eq!(own.elsewhere(), None);
    assert_eq!(own.parse("APP-7"), None);
    assert!(own.reads_answers());
    assert_eq!(own.account(), None);
}

#[test]
fn the_issues_of_another_repository() {
    let project = project(EXTERNAL);
    let external = project.provider();
    assert_eq!(external.kind(), Kind::External("Org/Lib".into()));
    let issue = IssueRef::External {
        repo: "Org/Lib".into(),
        number: 7,
    };
    assert_eq!(external.issue(7), issue);
    assert_eq!(project.issue_name(7), "Org/Lib#7");
    assert_eq!(external.elsewhere(), Some("Org/Lib"));
    assert_eq!(external.parse("Org/Lib#7"), None);
    assert!(external.reads_answers());
    assert_eq!(external.account(), None);
}

#[test]
fn the_issues_of_a_jira_project() {
    let project = project(JIRA);
    let jira = project.provider();
    assert_eq!(jira.kind(), Kind::Jira);
    assert_eq!(jira.issue(7), IssueRef::Jira("APP-7".into()));
    assert_eq!(project.issue_name(7), "APP-7");
    assert_eq!(jira.elsewhere(), Some("Jira"));
    assert_eq!(jira.parse("app-7"), Some(7));
    assert_eq!(jira.parse("KAFKA-7"), None);
    let page = "https://jira.example.org/browse/APP-7";
    assert_eq!(jira.page("APP-7").as_deref(), Some(page));
    // Jira's comments are not read for answers.
    assert!(!jira.reads_answers());
    let account = jira.account().unwrap();
    assert_eq!((account.id, account.token_env), ("jira", "JIRA_TOKEN"));
    assert_eq!(account.label(), "Jira APP");
}

/// A Jira server that says its version.
#[derive(Debug)]
struct Server;

#[async_trait]
impl Http for Server {
    async fn get(&self, _: &str, _: &Auth) -> Result<Value> {
        Ok(json!({ "version": "9.12" }))
    }
    async fn post(&self, _: &str, _: &Auth, _: &Value) -> Result<Value> {
        anyhow::bail!("not needed")
    }
}

/// A `gh` for which every issue is a pull request, titled with its path.
const GH: &str = r#"#!/bin/sh
printf 'HTTP/2.0 200 OK\r\n\r\n{"number":7,"title":"%s","state":"open","pull_request":{}}\n' "$3"
"#;

/// Each project's ticket calls go to its own tracker.
#[tokio::test]
async fn connects_each_project_to_its_tracker() {
    let dir = tempfile::tempdir().unwrap();
    let gh = dir.path().join("gh");
    std::fs::write(&gh, GH).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&gh, mode).unwrap();
    let clients = Clients {
        github: Arc::new(GitHub::new(gh.to_string_lossy().into_owned())),
        http: Arc::new(Server),
    };
    let connected = |yaml: &str| {
        let github = Arc::clone(&clients.github) as Arc<dyn TicketSource>;
        let trackers = Trackers::new(github);
        project(yaml)
            .provider()
            .connect(trackers, "me/app", &clients)
    };
    // The project's own pull requests are not issues.
    let own = connected(GITHUB).issue("me/app", 7).await.unwrap_err();
    assert!(own.is::<NotAnIssue>());
    // Those of another repository are tickets too, read there.
    let external = connected(EXTERNAL).issue("me/app", 7).await.unwrap();
    assert!(external.title.contains("repos/Org/Lib/issues/7"));
    let jira = connected(JIRA_NO_TOKEN);
    let access = jira.check_access("me/app").await.unwrap().unwrap();
    assert!(access.starts_with("Jira 9.12"), "{access}");
}
