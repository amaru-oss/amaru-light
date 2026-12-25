//! The stream of change notices, `GET /api/live`.

use super::{call, post, put};
use crate::{changes::Notice, testing::Fake, web::router};
use axum::{
    Router,
    body::{Body, BodyDataStream},
    http::{Request, StatusCode, header},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tower::ServiceExt;

/// An open stream, read event by event.
struct Page {
    body: BodyDataStream,
    text: String,
    last: String,
}

impl Page {
    /// Connect, after the event `last` if given, and read the greeting.
    async fn open(app: &Router, last: Option<&str>) -> Self {
        let mut request = Request::get("/api/live");
        if let Some(last) = last {
            request = request.header("last-event-id", last);
        }
        let request = request.body(Body::empty()).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers[header::CONTENT_TYPE], "text/event-stream");
        assert_eq!(headers["x-accel-buffering"], "no");
        let mut page = Self {
            body: response.into_body().into_data_stream(),
            text: String::new(),
            last: String::new(),
        };
        assert_eq!(page.next().await, Some(json!({})), "the greeting");
        page
    }

    /// The next event's data; `None` when none comes, or the stream ended.
    async fn next(&mut self) -> Option<Value> {
        while !self.text.contains("\n\n") {
            let chunk = tokio::time::timeout(Duration::from_millis(200), self.body.next());
            self.text += std::str::from_utf8(&chunk.await.ok()??.unwrap()).unwrap();
        }
        let (event, rest) = self.text.split_once("\n\n").unwrap();
        let field = |name: &str| event.lines().find_map(|l| l.strip_prefix(name));
        self.last = field("id: ").unwrap().to_owned();
        let data = serde_json::from_str(field("data: ").unwrap()).unwrap();
        self.text = rest.to_owned();
        Some(data)
    }

    async fn rest(&mut self) -> Vec<Value> {
        let mut all = Vec::new();
        while let Some(notice) = self.next().await {
            all.push(notice);
        }
        all
    }
}

#[tokio::test]
async fn a_changed_ticket_is_told_without_its_data() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let mut page = Page::open(&app, None).await;
    page.rest().await;
    let (_, body) = call(&app, post("/api/tickets", r#"{"issue":"me/app#4"}"#)).await;
    let id = &body["ticket"]["id"];
    let told = page.rest().await;
    assert!(told.contains(&json!({"kind": "ticket", "id": id})));
    let events = json!({"kind": "events", "ticket": id, "last": 1});
    assert!(told.contains(&events), "{told:#?}");
    let allowed = [
        "kind", "id", "ticket", "last", "changed", "run", "step", "what",
    ];
    for notice in &told {
        let mut keys = notice.as_object().unwrap().keys();
        assert!(keys.all(|k| allowed.contains(&k.as_str())), "{notice}");
    }
}

/// The page reads the settings again on the last notice: they must be the
/// new ones by then.
#[tokio::test]
async fn a_changed_setting_is_told_once_it_applies() {
    let fake = Fake::new("").await;
    let live = crate::live::Live::new(crate::lifecycle::Services::clone(&fake.svc));
    let app = crate::web::live_router(Arc::clone(&live), None);
    let mut page = Page::open(&app, None).await;
    page.rest().await;
    let secret = put("/api/secrets/SOME_KEY", r#"{"value":"hush-hush"}"#);
    assert_eq!(call(&app, secret).await.0, StatusCode::OK);
    let told = page.rest().await;
    assert_eq!(
        told,
        [
            json!({"kind": "config", "what": "secrets"}),
            json!({"kind": "config", "what": "settings"})
        ]
    );
}

#[tokio::test]
async fn a_page_that_reconnects_gets_what_it_missed() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let mut page = Page::open(&app, None).await;
    page.rest().await;
    let last = page.last.clone();
    drop(page);
    let changes = fake.svc.store.changes();
    changes.publish(Notice::Ticket { id: 7 });
    let mut again = Page::open(&app, Some(&last)).await;
    assert_eq!(again.rest().await, [json!({"kind": "ticket", "id": 7})]);
    // The daemon restarted since: its numbers start over.
    let mut stale = Page::open(&app, Some("1-1")).await;
    assert_eq!(stale.rest().await, [json!({"kind": "resync"})]);
    // It does not read while more is told than is kept.
    for id in 0..1_500 {
        changes.publish(Notice::Ticket { id });
    }
    assert_eq!(again.next().await, Some(json!({"kind": "resync"})));
    assert_eq!(again.rest().await, Vec::<Value>::new());
}

#[tokio::test]
async fn the_stream_needs_the_token() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), Some("s3cret".into()));
    let open = async |path: &str, auth: Option<&str>| {
        let mut request = Request::get(path);
        if let Some(auth) = auth {
            request = request.header(header::AUTHORIZATION, auth);
        }
        let request = request.body(Body::empty()).unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    };
    let refused = StatusCode::UNAUTHORIZED;
    assert_eq!(open("/api/live", None).await, refused);
    assert_eq!(open("/api/live", Some("Bearer s3cres")).await, refused);
    assert_eq!(open("/api/live?token=s3cret", None).await, refused);
    let right = Some("Bearer s3cret");
    assert_eq!(open("/api/live", right).await, StatusCode::OK);
}
