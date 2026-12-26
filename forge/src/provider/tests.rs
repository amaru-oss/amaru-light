use super::*;
use crate::{NotAnIssue, TicketSource};
use amaru_support::http::{Request, Response};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::json;

fn jira_settings(token_env: &str) -> JiraSettings {
    let url = "https://jira.example.org/";
    serde_json::from_value(json!({ "url": url, "project": "APP", "token_env": token_env })).unwrap()
}

#[test]
fn a_projects_own_issues() {
    let own = OwnIssues;
    assert_eq!(own.kind(), Kind::GitHub);
    assert_eq!(own.issue(7), IssueRef::GitHub(7));
    assert_eq!(own.elsewhere(), None);
    assert_eq!(own.labels_in("org/app"), Some("org/app"));
    assert_eq!(own.parse("APP-7"), None);
    assert!(own.reads_answers());
    assert_eq!(own.account(), None);
}

#[test]
fn the_issues_of_another_repository() {
    let external = ExternalIssues { from: "Org/Lib" };
    assert_eq!(external.kind(), Kind::External("Org/Lib".into()));
    let issue = IssueRef::External {
        repo: "Org/Lib".into(),
        number: 7,
    };
    assert_eq!(external.issue(7), issue);
    assert_eq!(external.elsewhere(), Some("Org/Lib"));
    assert_eq!(external.labels_in("org/app"), Some("Org/Lib"));
    assert_eq!(external.parse("Org/Lib#7"), None);
    assert!(external.reads_answers());
    assert_eq!(external.account(), None);
}

#[test]
fn the_issues_of_a_jira_project() {
    let settings = jira_settings("JIRA_TOKEN");
    let jira = JiraIssues(&settings);
    assert_eq!(jira.kind(), Kind::Jira);
    assert_eq!(jira.issue(7), IssueRef::Jira("APP-7".into()));
    assert_eq!(jira.elsewhere(), Some("Jira"));
    assert_eq!(jira.labels_in("org/app"), None);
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
impl HttpClient for Server {
    async fn send(&self, _: &Request) -> Result<Response> {
        Ok(Response {
            status: 200,
            body: json!({ "version": "9.12" }).to_string(),
            ..Response::default()
        })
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
    let connected = |provider: &dyn IssueProvider| {
        let github = Arc::clone(&clients.github) as Arc<dyn TicketSource>;
        let trackers = Trackers::new(github);
        provider.connect(trackers, "me/app", &clients)
    };
    // The project's own pull requests are not issues.
    let own = connected(&OwnIssues).issue("me/app", 7).await.unwrap_err();
    assert!(own.is::<NotAnIssue>());
    // Those of another repository are tickets too, read there.
    let external = connected(&ExternalIssues { from: "Org/Lib" })
        .issue("me/app", 7)
        .await
        .unwrap();
    assert!(external.title.contains("repos/Org/Lib/issues/7"));
    let jira = connected(&JiraIssues(&jira_settings("AMARU_TEST_NO_SUCH_TOKEN")));
    let access = jira.check_access("me/app").await.unwrap().unwrap();
    assert!(access.starts_with("Jira 9.12"), "{access}");
}
