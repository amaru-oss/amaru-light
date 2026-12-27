//! `/api/notifications`: the list, the cursor and what is read.

use super::*;
use crate::testing::Fake;

/// `n` tickets that each finished.
async fn finished(n: u64) -> (Fake, Router) {
    let fake = Fake::new("").await;
    for number in 1..=n {
        let ticket = fake.claim(number).await;
        let done = json!({"to": "DONE"});
        fake.svc.store.event(ticket.id, "STATE", &done).unwrap();
    }
    let app = router(Arc::clone(&fake.svc), None);
    (fake, app)
}

fn ids(page: &Value) -> Vec<i64> {
    let rows = page["notifications"].as_array().unwrap();
    rows.iter().map(|n| n["id"].as_i64().unwrap()).collect()
}

#[tokio::test]
async fn lists_the_newest_first_page_by_page() {
    let (_fake, app) = finished(3).await;
    let (status, page) = call(&app, get("/api/notifications?limit=2")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&page), [3, 2]);
    assert_eq!(
        (&page["next_before"], &page["unread"]),
        (&json!(2), &json!(3))
    );
    let first = &page["notifications"][0];
    assert_eq!(
        (&first["severity"], &first["kind"]),
        (&json!("success"), &json!("finished"))
    );
    let (_, page) = call(&app, get("/api/notifications?limit=2&before=2")).await;
    assert_eq!((ids(&page), &page["next_before"]), (vec![1], &Value::Null));
    let (_, page) = call(&app, get("/api/notifications?filter=errors")).await;
    assert_eq!((ids(&page), &page["unread"]), (vec![], &json!(3)));
    let (status, _) = call(&app, get("/api/notifications?filter=nonsense")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn marks_one_or_all_as_read() {
    let (_fake, app) = finished(3).await;
    let (status, read) = call(&app, post("/api/notifications/1/read", "")).await;
    assert_eq!((status, read["id"].as_i64()), (StatusCode::OK, Some(1)));
    assert!(read["read_at"].is_string() && read["resolved_at"].is_null());
    let (status, _) = call(&app, post("/api/notifications/9/read", "")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The third arrived after the page was loaded.
    let (status, left) = call(&app, post("/api/notifications/read", r#"{"up_to":2}"#)).await;
    assert_eq!((status, left), (StatusCode::OK, json!({"unread": 1})));
    let wrong = post("/api/notifications/read", r#"{"up_to":2,"all":true}"#);
    assert_eq!(call(&app, wrong).await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn reading_needs_the_action_header_and_the_token() {
    let (fake, app) = finished(1).await;
    let bare = Request::post("/api/notifications/1/read");
    let (status, _) = call(&app, bare.body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let locked = router(Arc::clone(&fake.svc), Some("secret".into()));
    for request in [
        get("/api/notifications"),
        post("/api/notifications/read", r#"{"up_to":1}"#),
    ] {
        assert_eq!(call(&locked, request).await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(fake.svc.store.unread_notifications().unwrap(), 1);
}
