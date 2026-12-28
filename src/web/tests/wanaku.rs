//! Wanaku on the MCP page: what it lists, the switches and the forwards.

use super::{call, delete, get, patch, post, put};
use crate::{
    mcp::{McpServerSpec, McpTransport},
    testing::Fake,
    web::{ACTION_HEADER, router},
};
use axum::{Router, http::StatusCode};
use serde_json::json;
use std::sync::Arc;

const DOCS: &str = "http://docs.example.test/mcp";

async fn app(hub: &simhub::Simhub) -> Router {
    let fake = Fake::with_wanaku_at(&hub.wanaku_url()).await;
    router(Arc::clone(&fake.svc), None)
}

#[tokio::test]
async fn lists_switches_and_changes_forwards() {
    let dir = tempfile::tempdir().unwrap();
    let hub = simhub::Simhub::start(dir.path()).await.unwrap();
    hub.offer(
        DOCS,
        "tools",
        json!({ "name": "a/b", "description": "Both." }),
    );
    let app = app(&hub).await;
    let spec = json!({ "name": "docs", "address": DOCS, "namespace": "amaru" });
    let (status, added) = call(&app, post("/api/wanaku/forwards", &spec.to_string())).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(
        (&added["available"], &added["managed"]),
        (&json!(true), &json!(false))
    );

    let off = json!({ "namespace": "amaru", "enabled": false }).to_string();
    let (status, entry) = call(&app, patch("/api/wanaku/tools/a%2Fb", &off)).await;
    assert_eq!(
        (status, &entry["enabled"]),
        (StatusCode::OK, &json!(false)),
        "{entry}"
    );
    let (status, all) = call(&app, get("/api/wanaku")).await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!(all["tools"][0]["enabled"], false);
    assert_eq!(all["tools"][0]["forward"], "docs");
    assert_eq!(all["namespace"], "amaru");
    refresh_move_and_remove(&app).await;
    assert!(hub.forwards().is_empty());
    hub.check_no_unknown().unwrap();
}

async fn refresh_move_and_remove(app: &Router) {
    let (status, _) = call(app, post("/api/wanaku/forwards/docs/refreshes", "")).await;
    assert_eq!(status, StatusCode::OK);
    let to = json!({ "address": DOCS, "namespace": "staging" }).to_string();
    let (status, moved) = call(app, put("/api/wanaku/forwards/docs", &to)).await;
    assert_eq!(
        (status, &moved["namespace"]),
        (StatusCode::OK, &json!("staging"))
    );
    let (status, _) = call(app, delete("/api/wanaku/forwards/docs")).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_refusal_keeps_its_status() {
    let dir = tempfile::tempdir().unwrap();
    let hub = simhub::Simhub::start(dir.path()).await.unwrap();
    let app = app(&hub).await;
    let forward = |name: &str, address: &str| {
        json!({ "name": name, "address": address, "namespace": "amaru" }).to_string()
    };
    let add = |body: String| post("/api/wanaku/forwards", &body);
    let (status, body) = call(&app, add(forward("docs", "ftp://x"))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, _) = call(&app, add(forward("a b", DOCS))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    call(&app, add(forward("docs", DOCS))).await;
    let (status, _) = call(&app, add(forward("docs", DOCS))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let to = json!({ "address": "http://unreachable.test/mcp", "namespace": "amaru" });
    let (status, body) = call(&app, put("/api/wanaku/forwards/docs", &to.to_string())).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(body["error"].as_str().unwrap().contains("discovery failed"));
    let (status, _) = call(&app, delete("/api/wanaku/forwards/nope")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let unknown = json!({ "namespace": "amaru", "enabled": true, "x": 1 }).to_string();
    let (status, _) = call(&app, patch("/api/wanaku/tools/a", &unknown)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut bare = delete("/api/wanaku/forwards/docs");
    bare.headers_mut().remove(ACTION_HEADER);
    let (status, _) = call(&app, bare).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_forward_cannot_take_the_id_of_a_disabled_mcp_server() {
    let dir = tempfile::tempdir().unwrap();
    let hub = simhub::Simhub::start(dir.path()).await.unwrap();
    let fake = Fake::with_wanaku_at(&hub.wanaku_url()).await;
    let server = McpServerSpec {
        name: "Docs".into(),
        transport: McpTransport::Http,
        url: DOCS.into(),
        enabled: false,
        ..McpServerSpec::default()
    };
    let store = &fake.svc.store;
    store.create_mcp_server(&server, None, &[]).unwrap();
    let app = router(Arc::clone(&fake.svc), None);
    let spec = json!({ "name": "docs", "address": DOCS, "namespace": "amaru" });
    let (status, body) = call(&app, post("/api/wanaku/forwards", &spec.to_string())).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("MCP server Docs"), "{error}");
    assert!(hub.forwards().is_empty());
}

#[tokio::test]
async fn off_and_not_answering_are_told_apart() {
    let fake = Fake::new("").await;
    let off = router(Arc::clone(&fake.svc), None);
    let (status, body) = call(&off, get("/api/wanaku")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "Wanaku is turned off");

    let fake = Fake::with_wanaku_at("http://127.0.0.1:9").await;
    let down = router(Arc::clone(&fake.svc), None);
    let (status, body) = call(&down, get("/api/wanaku")).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let error = body["error"].as_str().unwrap();
    assert!(
        error.contains("cannot reach Wanaku at http://127.0.0.1:9"),
        "{error}"
    );
}
