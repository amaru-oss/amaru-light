use super::*;
use crate::github::{Answer, GitHub, GitHubApi, Request};
use async_trait::async_trait;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// Answers each path with a body, or refuses it with a status.
#[derive(Debug, Default)]
struct Api {
    answers: BTreeMap<&'static str, Result<String, u16>>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl GitHubApi for Api {
    async fn send(&self, request: &Request) -> Result<Answer> {
        self.asked.lock().unwrap().push(request.path.clone());
        let refused = |status| Refused {
            status,
            message: format!("{} failed (HTTP {status})", request.path),
        };
        match self.answers.get(request.path.as_str()) {
            Some(Ok(body)) => Ok(Answer::Fresh {
                etag: None,
                body: body.clone(),
            }),
            Some(Err(status)) => Err(refused(*status).into()),
            None => Err(refused(404).into()),
        }
    }
}

fn repository(may: &str) -> Result<String, u16> {
    let (triage, push) = (may != "read", may == "write");
    Ok(format!(
        r#"{{"full_name": "x", "permissions": {{"pull": true, "triage": {triage}, "push": {push}}}}}"#
    ))
}

fn github<const N: usize>(answers: [(&'static str, Result<String, u16>); N]) -> (GitHub, Arc<Api>) {
    let api = Arc::new(Api {
        answers: BTreeMap::from(answers),
        asked: Mutex::default(),
    });
    (
        GitHub::with_api(Arc::clone(&api) as Arc<dyn GitHubApi>),
        api,
    )
}

fn uses() -> Uses {
    Uses {
        repo: "acme/app".into(),
        fork: Some("bot/app".into()),
        issues: Some("acme/app".into()),
        labels_pulls: false,
        asks_again: true,
    }
}

fn user() -> (&'static str, Result<String, u16>) {
    ("user", Ok(r#"{"login": "bot"}"#.into()))
}

#[tokio::test]
async fn a_bot_that_only_reads_is_told_once_what_to_grant() {
    let (forge, api) = github([
        ("repos/acme/app", repository("read")),
        ("repos/bot/app", repository("write")),
        user(),
    ]);
    let found = check(&forge, &uses(), None).await;
    let said: Vec<_> = found.findings.iter().map(|f| (f.id, f.outcome)).collect();
    let expected = [
        ("github:repo", Outcome::Ok),
        ("github:push", Outcome::Ok),
        ("github:rights", Outcome::Warning),
    ];
    assert_eq!(said, expected);
    let why = &found.findings[2].detail;
    assert!(why.starts_with("bot has only read access to acme/app"));
    assert!(why.contains("grant it triage access"));
    assert_eq!(found.rights, [("acme/app".to_owned(), Rights::Read)]);
    assert_eq!(api.asked.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn enough_rights_leave_nothing_to_say() {
    let (forge, _) = github([
        ("repos/acme/app", repository("triage")),
        ("repos/bot/app", repository("write")),
    ]);
    assert!(missing(&forge, &uses(), None).await.is_empty());
}

#[test]
fn a_token_is_refused_unknown_or_someones() {
    let found = signed_in(Ok("bot".into()));
    assert_eq!(found.outcome, Outcome::Ok);
    assert_eq!(found.detail, "signed in to GitHub as bot");
    let limit = "gh: API rate limit exceeded for user ID 1. (HTTP 403)";
    for (status, message, outcome) in [
        (
            403,
            "gh: Resource not accessible by integration (HTTP 403)",
            Outcome::Warning,
        ),
        (403, limit, Outcome::Failed),
        (401, "gh: Bad credentials (HTTP 401)", Outcome::Failed),
    ] {
        let message = message.to_owned();
        let found = signed_in(Err(Refused {
            status,
            message: message.clone(),
        }
        .into()));
        assert_eq!(found.outcome, outcome, "{message}");
        assert_eq!(found.detail == message, outcome == Outcome::Failed);
    }
}
