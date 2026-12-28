use super::*;
use crate::testing::plugin_manifest;
use amaru_support::http::Response as Answered;
use anyhow::Result;
use std::sync::Mutex;

/// A server that repeats the token it got.
#[derive(Debug, Default)]
struct Echo(Mutex<Vec<Request>>);

#[async_trait::async_trait]
impl HttpClient for Echo {
    async fn send(&self, request: &Request) -> Result<Answered> {
        self.0.lock().unwrap().push(request.clone());
        let said = request.headers[0].1.clone();
        Ok(Answered {
            status: 200,
            headers: vec![("X-Said".into(), said.clone())],
            body: said,
        })
    }
}

fn gate<'a>(http: &'a dyn HttpClient, token: Option<&str>) -> Gate<'a> {
    let version = PluginVersion {
        version: "1.0.0".into(),
        digest: String::new(),
        source: String::new(),
        size: 0,
        manifest: serde_json::from_value(plugin_manifest("1.0.0")).unwrap(),
        approval: None,
        created_at: String::new(),
    };
    let approval = Approval {
        hosts: [
            ("api".to_owned(), "https://api.example.com".to_owned()),
            ("more".to_owned(), "https://more.example.com".to_owned()),
        ]
        .into(),
        secrets: [("TOKEN".to_owned(), "CHAT_TOKEN".to_owned())].into(),
    };
    let lookup = |name: &str| token.filter(|_| name == "CHAT_TOKEN").map(str::to_owned);
    Gate::new(http, &version, &approval, &lookup)
}

fn fetch(path: &str, authorization: &str) -> Fetch {
    Fetch {
        host: "api".into(),
        method: "POST".into(),
        path: path.into(),
        headers: vec![("Authorization".into(), authorization.into())],
        body: Some("hi".into()),
    }
}

#[tokio::test]
async fn puts_the_secret_in_and_takes_it_out_again() {
    let echo = Echo::default();
    let mut gate = gate(&echo, Some("s3cr3t"));
    let request = gate.check(&fetch("/say?a=1", "Bearer ${TOKEN}")).unwrap();
    assert_eq!(request.url, "https://api.example.com/say?a=1");
    let answer = gate.send(&request).await.unwrap();
    assert_eq!(answer.body, "Bearer •••");
    assert_eq!(answer.headers[0].1, "Bearer •••");
    assert_eq!(echo.0.lock().unwrap()[0].headers[0].1, "Bearer s3cr3t");
}

#[test]
fn sends_nothing_to_another_server() {
    let echo = Echo::default();
    let mut gate = gate(&echo, Some("s3cr3t"));
    for path in [
        "",
        "say",
        "@evil.example",
        "/a b",
        "/{a,b}",
        "/[1-9]",
        "/a#b",
        "/a\nb",
        "/é",
    ] {
        assert!(gate.check(&fetch(path, "x")).is_err(), "{path:?}");
    }
    let mut other = fetch("/say", "x");
    other.host = "https://evil.example".into();
    assert!(gate.check(&other).unwrap_err().contains("nobody approved"));
}

#[test]
fn a_secret_goes_only_to_its_host() {
    let echo = Echo::default();
    let mut to_more = fetch("/say", "${TOKEN}");
    to_more.host = "more".into();
    let mut open = gate(&echo, Some("s3cr3t"));
    let why = open.check(&to_more).unwrap_err();
    assert!(why.contains("no secret TOKEN for more"), "{why}");
    // Not a secret of the plugin, though one of Amaru's.
    let why = open.check(&fetch("/say", "${CHAT_TOKEN}")).unwrap_err();
    assert!(why.contains("no secret CHAT_TOKEN"), "{why}");
    let why = gate(&echo, None)
        .check(&fetch("/say", "${TOKEN}"))
        .unwrap_err();
    assert!(why.contains("not set"), "{why}");
}

#[test]
fn refuses_what_would_change_the_request() {
    let echo = Echo::default();
    let refused = |change: &dyn Fn(&mut Fetch), token: &str| {
        let mut f = fetch("/say", "x");
        change(&mut f);
        gate(&echo, Some(token)).check(&f).unwrap_err()
    };
    let header = |name: &str, value: &str| vec![(name.to_owned(), value.to_owned())];
    for name in ["Host", "content-length", "@/etc/passwd", "A: b", ""] {
        let why = refused(&|f| f.headers = header(name, "x"), "t");
        assert!(why.contains("not allowed"), "{name}: {why}");
    }
    let lines = "several lines";
    assert!(refused(&|f| f.headers = header("X", "a\r\nHost: b"), "t").contains(lines));
    assert!(refused(&|f| f.headers = header("X", "${TOKEN}"), "a\nb").contains(lines));
    assert!(refused(&|f| f.method = "TRACE".into(), "t").contains("TRACE"));
    assert!(refused(&|f| f.body = Some("x".repeat(MAX_BODY + 1)), "t").contains("larger"));
}

#[test]
fn a_run_sends_only_so_many_requests() {
    let echo = Echo::default();
    let mut gate = gate(&echo, None);
    for _ in 0..MAX_REQUESTS {
        gate.check(&fetch("/say", "x")).unwrap();
    }
    assert!(gate.check(&fetch("/say", "x")).is_err());
}
