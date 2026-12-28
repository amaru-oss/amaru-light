//! Plugins: installing, approving, turning off and removing them.

use super::{ACTION_HEADER, Request, call, delete, get, patch, put};
use crate::{
    testing::{Fake, plugin_file, plugin_step, write_script},
    web::router,
    workflow::{builtin::default_graph, model::NodeKind},
};
use axum::{Router, body::Body, http::StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;

/// A daemon whose process for plugins says `said` about every file.
pub(super) async fn daemon(said: &str) -> (Fake, Router) {
    let fake = Fake::new("").await;
    let script = format!("#!/bin/sh\nread -r order\necho '{said}'\n");
    write_script(&fake.svc.plugin_host, &script);
    let app = router(Arc::clone(&fake.svc), None);
    (fake, app)
}

async fn install(app: &Router, file: Vec<u8>) -> (StatusCode, Value) {
    let request = Request::post("/api/plugins")
        .header(ACTION_HEADER, "1")
        .body(Body::from(file));
    call(app, request.unwrap()).await
}

async fn approve(app: &Router, approval: &Value) -> (StatusCode, Value) {
    let path = "/api/plugins/say/versions/1.0.0/approval";
    call(app, put(path, &approval.to_string())).await
}

#[tokio::test]
async fn installs_approves_and_turns_off_a_plugin() {
    let (_fake, app) = daemon("\"ready\"").await;
    let (status, body) = install(&app, plugin_file("1.0.0")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["versions"][0]["approval"], Value::Null);
    let (status, body) = approve(&app, &json!({"hosts": {}, "secrets": {}})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let approval = json!({"hosts": {"api": "https://chat.example.com"},
                          "secrets": {"TOKEN": "NOT_SET_ANYWHERE"}});
    let (status, body) = approve(&app, &approval).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["versions"][0]["approval"], approval);
    assert_eq!(
        body["versions"][0]["missing_secrets"],
        json!(["NOT_SET_ANYWHERE"])
    );
    let (_, body) = call(&app, patch("/api/plugins/say", r#"{"enabled":false}"#)).await;
    assert_eq!(body["enabled"], false);
    let (_, list) = call(&app, get("/api/plugins")).await;
    assert_eq!(list, json!([body]));
    let (status, _) = call(&app, delete("/api/plugins/say")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, get("/api/plugins/say")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refuses_a_file_that_is_no_plugin_or_does_not_load() {
    let (_fake, app) = daemon(r#"{"broke":"it imports wasi:cli/exit"}"#).await;
    let (status, body) = install(&app, b"hello".to_vec()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("not a WebAssembly")
    );
    let (status, body) = install(&app, plugin_file("1.0.0")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].as_str().unwrap().contains("wasi:cli/exit"));
    let (_, list) = call(&app, get("/api/plugins")).await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn takes_a_file_as_large_as_plugins_are() {
    let (_fake, app) = daemon("\"ready\"").await;
    let large = amaru_plugin::stand_in::with_section(
        plugin_file("1.0.0"),
        "names",
        &vec![0; 3 * 1024 * 1024],
    );
    let (status, body) = install(&app, large).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_workflow_is_published_once_its_plugin_can_run() {
    let (_fake, app) = daemon("\"ready\"").await;
    let (_, body) = install(&app, plugin_file("1.0.0")).await;
    let digest = body["versions"][0]["digest"].as_str().unwrap();
    let mut graph = default_graph();
    graph.nodes[1].kind = NodeKind::Plugin(Box::new(plugin_step(digest)));
    let graph = json!({"graph": graph}).to_string();
    let check = || super::post("/api/workflows/validate", &graph);
    let (_, found) = call(&app, check()).await;
    let first = found["issues"][0]["message"].as_str().unwrap();
    assert!(
        first.contains("Nobody approved yet what version 1.0.0"),
        "{found}"
    );
    let approval = json!({"hosts": {"api": "https://chat.example.com"},
                          "secrets": {"TOKEN": "PATH"}});
    approve(&app, &approval).await;
    let (_, found) = call(&app, check()).await;
    assert_eq!(found["valid"], true, "{found}");
}
