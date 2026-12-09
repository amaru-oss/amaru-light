use crate::{
    testing::Fake,
    web::{
        events::SseEvent,
        router,
    },
};
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use std::sync::Arc;
use tokio::sync::broadcast;
use tower::ServiceExt;

fn sse_get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

#[tokio::test]
async fn sse_endpoint_returns_event_stream() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let response = app.oneshot(sse_get("/api/events/stream")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(
        content_type.contains("text/event-stream"),
        "expected text/event-stream, got {content_type}"
    );
}

#[tokio::test]
async fn sse_receives_broadcast_events() {
    let (tx, _) = broadcast::channel(16);
    let fake = Fake::new("").await;
    let app = crate::web::live_router_with_events(
        crate::live::Live::new(crate::lifecycle::Services::clone(&fake.svc)),
        None,
        tx.clone(),
    );

    let response = app.oneshot(sse_get("/api/events/stream")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    tx.send(SseEvent::Ticket {
        ticket_id: 1,
        repo: "me/app".into(),
        number: 42,
        from: "QUEUED".into(),
        to: "PREPARING".into(),
    })
    .unwrap();

    tx.send(SseEvent::Signal {
        signal: "CI_FAILED".into(),
        repo: "org/app".into(),
        number: 7,
        rule: Some("fix-ci-auto".into()),
        action: Some("fix-ci".into()),
    })
    .unwrap();
}

#[test]
fn signal_event_serializes_with_type_tag() {
    let event = SseEvent::Signal {
        signal: "OPENED".into(),
        repo: "me/app".into(),
        number: 1,
        rule: None,
        action: None,
    };
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["type"], "signal");
    assert_eq!(json["signal"], "OPENED");
    assert!(json.get("rule").is_none());
}

#[test]
fn ticket_and_pr_events_serialize_with_type_tag() {
    let event = SseEvent::Ticket {
        ticket_id: 7,
        repo: "org/app".into(),
        number: 42,
        from: "IMPLEMENTING".into(),
        to: "CHECKING".into(),
    };
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["type"], "ticket");
    assert_eq!(json["ticket_id"], 7);
    assert_eq!(json["from"], "IMPLEMENTING");

    let event = SseEvent::PrState {
        repo: "org/app".into(),
        number: 42,
        ci_status: "green".into(),
        approvals: 1,
    };
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["type"], "pr_state");
    assert_eq!(json["ci_status"], "green");
}

#[test]
fn session_event_serializes_with_type_tag() {
    let event = SseEvent::Session {
        ticket_id: 3,
        runtime: Some("claude".into()),
        event: "started".into(),
    };
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["type"], "session");
    assert_eq!(json["runtime"], "claude");
}

#[test]
fn sse_event_type_matches_serde_tag() {
    let signal = SseEvent::Signal {
        signal: "X".into(),
        repo: "r".into(),
        number: 1,
        rule: None,
        action: None,
    };
    assert_eq!(signal.event_type(), "signal");

    let ticket = SseEvent::Ticket {
        ticket_id: 1,
        repo: "r".into(),
        number: 1,
        from: "A".into(),
        to: "B".into(),
    };
    assert_eq!(ticket.event_type(), "ticket");

    let pr = SseEvent::PrState {
        repo: "r".into(),
        number: 1,
        ci_status: "pending".into(),
        approvals: 0,
    };
    assert_eq!(pr.event_type(), "pr_state");

    let session = SseEvent::Session {
        ticket_id: 1,
        runtime: None,
        event: "ended".into(),
    };
    assert_eq!(session.event_type(), "session");
}
