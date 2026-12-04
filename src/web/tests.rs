use super::*;
use crate::testing::Fake;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn call(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

fn post(path: &str, body: &str) -> Request<Body> {
    Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header(ACTION_HEADER, "1")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn claims_lists_and_acts_on_tickets() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (status, body) = call(&app, post("/api/tickets", r#"{"issue":"me/app#4"}"#)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["outcome"], "queued");
    assert_eq!(
        body["ticket"]["issue_url"],
        "https://github.com/me/app/issues/4"
    );
    let id = body["ticket"]["id"].as_i64().unwrap();
    let (_, body) = call(&app, post("/api/tickets", r#"{"issue":"me/app#4"}"#)).await;
    assert_eq!(body["outcome"], "exists");
    let (status, list) = call(&app, get("/api/tickets")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["state"], "QUEUED");
    let (_, events) = call(&app, get(&format!("/api/tickets/{id}/events"))).await;
    assert_eq!(events[0]["kind"], "CLAIMED");
    let (status, body) = call(&app, post(&format!("/api/tickets/{id}/unblock"), "")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].as_str().unwrap().contains("not blocked"));
    let (status, body) = call(&app, post(&format!("/api/tickets/{id}/cancel"), "")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "CANCELLED");
    let (status, _) = call(&app, get("/api/tickets/99")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn keeps_guidance_for_the_agent() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let id = fake.claim(4).await.id;
    let guide = format!("/api/tickets/{id}/guide");
    let (status, _) = call(&app, post(&guide, r#"{"text":"  "}"#)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, body) = call(&app, post(&guide, r#"{"text":"use ring"}"#)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "QUEUED");
    let pending = fake.svc.store.pending_guidance(id).unwrap();
    assert_eq!(
        (pending[0].by.as_str(), pending[0].text.as_str()),
        ("web", "use ring")
    );
    let (status, _) = call(&app, post("/api/tickets/99/guide", r#"{"text":"x"}"#)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn chooses_agents_for_tickets_and_projects() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (_, info) = call(&app, get("/api/info")).await;
    assert_eq!(info["agent_names"], json!(["claude", "other"]));
    assert_eq!(info["projects"][0]["agent"], "claude");
    let claim = r#"{"issue":"me/app#4","agent":"other"}"#;
    let (status, body) = call(&app, post("/api/tickets", claim)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["ticket"]["agent"], "other");
    let id = body["ticket"]["id"].as_i64().unwrap();
    let path = format!("/api/tickets/{id}/agent");
    let (status, body) = call(&app, post(&path, r#"{"agent":"claude"}"#)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["agent"], "claude");
    let (status, body) = call(&app, post(&path, r#"{"agent":"nope"}"#)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].as_str().unwrap().contains("claude, other"));
    let (status, _) = call(&app, post("/api/tickets/99/agent", r#"{"agent":"claude"}"#)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let default = r#"{"repo":"me/app","agent":"other"}"#;
    let (status, body) = call(&app, post("/api/projects/agent", default)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["agent"], "other");
    assert_eq!(body["project"]["agent"], "other");
    assert_eq!(body["project"]["configured_agent"], "claude");
    let (_, agents) = call(&app, get("/api/agents")).await;
    assert_eq!(agents[1]["used_by"], json!(["me/app"]));
    let (_, body) = call(&app, post("/api/projects/agent", r#"{"repo":"me/app"}"#)).await;
    assert_eq!(body["agent"], "claude");
}

#[tokio::test]
async fn shows_the_settings_files_without_secrets() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (_, info) = call(&app, get("/api/info")).await;
    let project = &info["projects"][0];
    assert_eq!(project["self_review"], "off");
    assert_eq!(project["jira_token_set"], false);
    assert_eq!(project["settings"]["branch_prefix"], "amaru/");
    assert_eq!(project["settings"]["step_timeout"], "45m");
    assert_eq!(project["settings"]["workspace"]["keep_blocked"], "7d");
    assert_eq!(project["settings"]["review"]["self"], "off");
    let daemon = &info["daemon"];
    assert_eq!(daemon["poll_interval"], "1s");
    assert_eq!(
        daemon["agents"]["other"]["env_names"],
        json!(["FAKE_AGENT"])
    );
    assert_eq!(daemon["guard"]["on_error"], "block");
    // The value of an agent's environment variable never leaves the daemon.
    let text = info.to_string();
    assert!(text.contains("FAKE_AGENT"));
    assert!(!text.contains("\"FAKE_AGENT\":"));
    assert!(!text.contains(":\"other\"}"));
}

#[tokio::test]
async fn reports_settings_and_serves_the_page() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (status, info) = call(&app, get("/api/info")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["projects"][0]["repo"], "me/app");
    assert_eq!(info["projects"][0]["waiting_for_sign_in"], json!([]));
    assert_eq!(info["projects"][0]["analyze_label"], json!(null));
    assert_eq!(info["projects"][0]["tickets_from"], json!(null));
    fake.svc.sign_ins.record(
        "claude",
        crate::login::Readiness {
            ready: false,
            detail: "Not logged in".into(),
            checked_at: String::new(),
        },
    );
    let (_, info) = call(&app, get("/api/info")).await;
    assert_eq!(
        info["projects"][0]["waiting_for_sign_in"],
        json!(["claude"])
    );
    assert_eq!(info["agents"]["claude"]["ready"], false);
    let response = app.clone().oneshot(get("/")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let policy = response.headers().get(header::CONTENT_SECURITY_POLICY);
    assert!(policy.is_some());
}

#[tokio::test]
async fn refuses_changes_without_the_action_header() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let request = Request::post("/api/tickets")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"issue":"me/app#4"}"#))
        .unwrap();
    let (status, _) = call(&app, request).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(fake.svc.store.recent(10).unwrap().is_empty());
}

#[tokio::test]
async fn requires_the_token_when_one_is_set() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), Some("s3cret".into()));
    let (status, _) = call(&app, get("/api/tickets")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, get("/api/health")).await;
    assert_eq!(status, StatusCode::OK);
    let wrong = Request::get("/api/tickets")
        .header(header::AUTHORIZATION, "Bearer s3cres")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, wrong).await.0, StatusCode::UNAUTHORIZED);
    let right = Request::get("/api/tickets")
        .header(header::AUTHORIZATION, "Bearer s3cret")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, right).await.0, StatusCode::OK);
    assert_eq!(call(&app, get("/")).await.0, StatusCode::OK);
}

#[test]
fn compares_tokens_fully() {
    assert!(same(b"abc", b"abc"));
    assert!(!same(b"abc", b"abd"));
    assert!(!same(b"abc", b"abcd"));
}

#[tokio::test]
async fn lists_agents_and_their_sign_in() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (status, list) = call(&app, get("/api/agents")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list[0]["name"], "claude");
    assert_eq!(list[0]["driver"], "claude");
    assert!(
        list[0]["login_command"]
            .as_str()
            .unwrap()
            .ends_with(" auth login")
    );
    assert_eq!(list[0]["used_by"][0], "me/app");
    assert!(list[0]["login"].is_null());
    let (status, _) = call(&app, get("/api/agents/claude/login")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, get("/api/agents/nope/status")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, post("/api/agents/claude/login/cancel", "")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn refuses_a_key_sign_in_the_agent_lacks() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (_, list) = call(&app, get("/api/agents")).await;
    assert!(list[0]["key_login_command"].is_null());
    let (status, body) = call(&app, post("/api/agents/claude/login", r#"{"key":"sk-1"}"#)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!body.to_string().contains("sk-1"));
}

#[tokio::test]
async fn lists_how_each_agent_is_installed() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (_, list) = call(&app, get("/api/agents")).await;
    let command = list[0]["install_command"].as_str().unwrap();
    assert!(command.starts_with("npm install --global"));
    assert!(command.ends_with("@anthropic-ai/claude-code"));
    assert!(list[0]["install"].is_null());
    assert!(list[0]["installed"].is_boolean());
    let (status, _) = call(&app, get("/api/agents/claude/install")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, post("/api/agents/claude/install/cancel", "")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn lists_and_cleans_worktrees() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let mut ticket = fake.drive(fake.claim(1).await).await;
    let worktree = ticket.worktree.clone().unwrap();
    std::fs::write(worktree.join("big"), vec![0u8; 4096]).unwrap();
    let (status, body) = call(&app, get("/api/worktrees")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["worktrees"][0]["usage"], "active");
    assert_eq!(body["worktrees"][0]["ticket"], ticket.id);
    assert_eq!(body["worktrees"][0]["reference"], "me/app#1");
    assert!(body["total_bytes"].as_u64().unwrap() >= 4096);

    ticket.state = crate::ticket::State::Blocked;
    fake.svc.store.save(&ticket).unwrap();
    let (_, body) = call(&app, get("/api/worktrees")).await;
    assert_eq!(body["worktrees"][0]["usage"], "blocked");
    let (status, body) = call(&app, post("/api/worktrees/clean", "{}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["deleted"].as_array().unwrap().len(), 0);
    assert!(worktree.exists());

    let (status, body) = call(&app, post("/api/worktrees/clean", r#"{"blocked":true}"#)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["deleted"].as_array().unwrap().len(), 1);
    assert!(body["freed_bytes"].as_u64().unwrap() >= 4096);
    assert!(!worktree.exists());
    let (_, body) = call(&app, get("/api/worktrees")).await;
    assert_eq!(body["worktrees"].as_array().unwrap().len(), 0);
    // Changes need the action header.
    let bare = Request::post("/api/worktrees/clean")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, bare).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn lists_what_the_agent_has_not_had_yet() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let id = fake.claim(4).await.id;
    let path = format!("/api/tickets/{id}/pending");
    let (status, body) = call(&app, get(&path)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "guidance": [], "check_skips": [] }));
    call(
        &app,
        post(
            &format!("/api/tickets/{id}/guide"),
            r#"{"text":"use ring"}"#,
        ),
    )
    .await;
    fake.svc.store.add_check_skip(id, "web").unwrap();
    let (_, body) = call(&app, get(&path)).await;
    assert_eq!(body["guidance"][0]["text"], "use ring");
    assert_eq!(body["guidance"][0]["by"], "web");
    assert_eq!(body["check_skips"][0]["by"], "web");
    fake.svc.store.take_check_skip(id).unwrap();
    let (_, body) = call(&app, get(&path)).await;
    assert_eq!(body["check_skips"], json!([]));
    let (status, _) = call(&app, get("/api/tickets/99/pending")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn serves_the_page_with_a_fresh_style_nonce() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let policy = |response: &Response| {
        response
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let first = app.clone().oneshot(get("/")).await.unwrap();
    let second = app.clone().oneshot(get("/")).await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    assert!(policy(&first).contains("script-src 'self';"));
    assert!(policy(&first).contains("'nonce-"));
    assert_ne!(policy(&first), policy(&second));
    let body = to_bytes(first.into_body(), 1 << 20).await.unwrap();
    assert!(!String::from_utf8_lossy(&body).contains("__CSP_NONCE__"));
    let response = app
        .clone()
        .oneshot(get("/assets/missing.js"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let (status, body) = call(&app, get("/api/missing")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].as_str().unwrap().contains("/api/missing"));
}

/// Tickets 1..=n of `me/app`, titled `Ticket <n>`; every third is done.
fn seed(fake: &Fake, n: u64) {
    for number in 1..=n {
        let title = format!("Ticket {number}");
        let origin = crate::ticket::Origin::Manual;
        let mut ticket = fake
            .svc
            .store
            .claim("me/app", number, &title, origin)
            .unwrap()
            .unwrap();
        if number % 3 == 0 {
            ticket.state = crate::ticket::State::Done;
            ticket.branch = Some(format!("amaru/{number}-done"));
            fake.svc.store.save(&ticket).unwrap();
        }
    }
}

#[tokio::test]
async fn pages_searches_and_sorts_tickets() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    seed(&fake, 30);
    let (_, page) = call(&app, get("/api/tickets?page=2&per_page=12")).await;
    assert_eq!(
        (page["total"].as_i64(), page["page"].as_i64()),
        (Some(30), Some(2))
    );
    assert_eq!(page["tickets"].as_array().unwrap().len(), 12);
    assert_eq!(page["tickets"][0]["number"], 18);
    let (_, page) = call(&app, get("/api/tickets?page=3&per_page=12")).await;
    assert_eq!(page["tickets"].as_array().unwrap().len(), 6);
    let (_, page) = call(&app, get("/api/tickets?page=1&per_page=1000")).await;
    assert_eq!(page["per_page"], 100);
}

#[tokio::test]
async fn filters_and_searches_ticket_pages() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    seed(&fake, 30);
    let (_, page) = call(&app, get("/api/tickets?page=1&state=DONE")).await;
    assert_eq!(page["total"], 10);
    let (_, page) = call(
        &app,
        get("/api/tickets?page=1&state=QUEUED,DONE&sort=id&dir=asc"),
    )
    .await;
    assert_eq!(
        (
            page["total"].as_i64(),
            page["tickets"][0]["number"].as_i64()
        ),
        (Some(30), Some(1))
    );
    let (_, page) = call(&app, get("/api/tickets?page=1&q=ticket%2027")).await;
    assert_eq!(page["total"], 1);
    let (_, page) = call(&app, get("/api/tickets?page=1&q=27-done")).await;
    assert_eq!(page["tickets"][0]["number"], 27);
    let (_, page) = call(&app, get("/api/tickets?page=1&q=%2312")).await;
    assert_eq!(page["tickets"][0]["number"], 12);
    let (_, page) = call(&app, get("/api/tickets?page=1&q=%25")).await;
    assert_eq!(page["total"], 0);
}

#[tokio::test]
async fn sorts_ticket_pages_and_keeps_the_plain_list() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    seed(&fake, 30);
    let (_, page) = call(
        &app,
        get("/api/tickets?page=1&sort=title&dir=asc&per_page=2"),
    )
    .await;
    assert_eq!(page["tickets"][0]["title"], "Ticket 1");
    let (_, page) = call(
        &app,
        get("/api/tickets?page=1&goal=implement&origin=manual&repo=ME/app"),
    )
    .await;
    assert_eq!(page["total"], 30);
    let (_, list) = call(&app, get("/api/tickets?limit=5")).await;
    assert_eq!(list.as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn refuses_unknown_list_values() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    seed(&fake, 2);
    for query in [
        "sort=id%3BDROP%20TABLE%20tickets",
        "dir=sideways",
        "state=NOPE",
        "origin=x",
        "goal=x",
    ] {
        let (status, body) = call(&app, get(&format!("/api/tickets?page=1&{query}"))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
        assert!(body["error"].is_string());
    }
    let (_, page) = call(&app, get("/api/tickets?page=1&q=%27%20OR%201%3D1%20--")).await;
    assert_eq!(page["total"], 0);
    let (_, page) = call(&app, get("/api/tickets?page=1")).await;
    assert_eq!(page["total"], 2);
}

#[tokio::test]
async fn counts_tickets_and_pages_by_agent() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    seed(&fake, 6);
    let (status, _) = call(&app, post("/api/tickets/1/agent", r#"{"agent":"other"}"#)).await;
    assert_eq!(status, StatusCode::OK);
    let (_, counts) = call(&app, get("/api/tickets/counts")).await;
    assert_eq!(counts["total"], 6);
    assert_eq!(counts["by_state"]["DONE"], 2);
    assert_eq!(counts["by_state"]["QUEUED"], 4);
    assert_eq!(counts["by_agent"], json!({ "claude": 3, "other": 1 }));
    let (_, counts) = call(&app, get("/api/tickets/counts?repo=someone/else")).await;
    assert_eq!(counts["total"], 0);
    let (_, page) = call(&app, get("/api/tickets?page=1&agent=other")).await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["tickets"][0]["agent"], "other");
    let (_, page) = call(&app, get("/api/tickets?page=2&per_page=2&agent=claude")).await;
    assert_eq!(page["total"], 5);
    assert_eq!(page["tickets"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn lists_a_projects_activity_newest_first() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    seed(&fake, 3);
    let (_, first) = call(&app, get("/api/projects/events?repo=me/app&limit=2")).await;
    let events = first["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert!(events[0]["id"].as_i64() > events[1]["id"].as_i64());
    assert_eq!(events[0]["reference"], "me/app#3");
    assert_eq!(events[0]["title"], "Ticket 3");
    let before = first["next_before"].as_i64().unwrap();
    let (_, rest) = call(
        &app,
        get(&format!("/api/projects/events?repo=me/app&before={before}")),
    )
    .await;
    assert!(
        rest["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["id"].as_i64() < Some(before))
    );
    assert_eq!(rest["next_before"], json!(null));
    let (status, _) = call(&app, get("/api/projects/events?repo=nobody/here")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
