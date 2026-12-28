//! Marketplaces: adding, reading and removing them, and installing from one.

use super::{call, delete, get, plugins::daemon, post};
use crate::{
    plugins::market::DEFAULT,
    testing::{Fake, plugin_file, plugin_offer},
};
use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use std::time::Duration;

const ACME: &str = "/api/marketplaces/acme/plugins";

/// What `repo` offers: the plugin in these versions of its index.
fn offers(fake: &Fake, repo: &str, version: &str) -> Value {
    let offer = plugin_offer(version);
    let index = json!({ "plugins": [offer] }).to_string();
    fake.forge.put_file(repo, "index.json", index.into_bytes());
    let file = offer["file"].as_str().unwrap();
    fake.forge.put_file(repo, file, plugin_file(version));
    offer
}

async fn add(app: &Router, repo: &str) -> (StatusCode, Value) {
    let body = json!({ "repo": repo }).to_string();
    call(app, post("/api/marketplaces", &body)).await
}

async fn install(app: &Router, offer: &Value, address: &str) -> (StatusCode, Value) {
    let approval = json!({ "hosts": { "api": address }, "secrets": { "TOKEN": "PATH" } });
    let body = json!({ "digest": offer["digest"], "approval": approval }).to_string();
    call(app, post(&format!("{ACME}/plugins/say"), &body)).await
}

#[tokio::test]
async fn adding_a_marketplace_lists_its_plugins_and_installs_none() {
    let (fake, app) = daemon("\"ready\"").await;
    let (status, body) = add(&app, "acme/plugins").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].as_str().unwrap().contains("no index.json"));
    let offer = offers(&fake, "acme/plugins", "1.0.0");
    let body = r#"{"repo":"https://github.com/acme/plugins"}"#;
    let (_, seen) = call(&app, post("/api/marketplace-previews", body)).await;
    assert_eq!(
        seen,
        json!({"repo": "acme/plugins", "plugins": [offer], "problems": []})
    );
    let (status, added) = add(&app, "https://github.com/acme/plugins").await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(added["plugins"], json!([offer]));
    assert_eq!(add(&app, "ACME/plugins").await.0, StatusCode::CONFLICT);
    let (_, all) = call(&app, get("/api/marketplaces")).await;
    assert_eq!(all[1], added);
    assert_eq!(call(&app, get("/api/plugins")).await.1, json!([]));
    assert_eq!(call(&app, delete(ACME)).await.0, StatusCode::OK);
    assert_eq!(call(&app, delete(ACME)).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn installs_what_was_approved_and_nothing_newer() {
    let (fake, app) = daemon("\"ready\"").await;
    let first = offers(&fake, "acme/plugins", "1.0.0");
    add(&app, "acme/plugins").await;
    let (status, _) = install(&app, &first, "not an address").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, plugin) = install(&app, &first, "https://chat.example.com").await;
    assert_eq!(status, StatusCode::OK, "{plugin}");
    let version = &plugin["versions"][0];
    assert_eq!(version["source"], "acme/plugins");
    assert_eq!(
        version["approval"]["hosts"]["api"],
        "https://chat.example.com"
    );
    // The marketplace moved on: the old file is no longer what is offered.
    let next = offers(&fake, "acme/plugins", "1.1.0");
    let (_, read) = call(&app, post(&format!("{ACME}/refreshes"), "")).await;
    assert_eq!(read["plugins"], json!([next]));
    let (status, body) = install(&app, &first, "https://chat.example.com").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (_, plugin) = install(&app, &next, "https://chat.example.com").await;
    assert_eq!(plugin["versions"].as_array().unwrap().len(), 2);
    let gone = call(
        &app,
        post(
            &format!("{ACME}/plugins/other"),
            r#"{"digest":"","approval":{}}"#,
        ),
    );
    assert_eq!(gone.await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_failed_install_leaves_nothing_behind() {
    let (fake, app) = daemon(r#"{"broke":"it imports wasi:cli/exit"}"#).await;
    let offer = offers(&fake, "acme/plugins", "1.0.0");
    add(&app, "acme/plugins").await;
    let (status, _) = install(&app, &offer, "https://chat.example.com").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(call(&app, get("/api/plugins")).await.1, json!([]));
}

#[tokio::test]
async fn opening_the_page_reads_a_marketplace_that_was_never_read() {
    let (fake, app) = daemon("\"ready\"").await;
    let offer = offers(&fake, DEFAULT, "1.0.0");
    let (_, before) = call(&app, get("/api/marketplaces")).await;
    assert_eq!(
        (&before[0]["default"], &before[0]["read_at"]),
        (&json!(true), &Value::Null)
    );
    for _ in 0..100 {
        let (_, all) = call(&app, get("/api/marketplaces")).await;
        if all[0]["plugins"] == json!([offer]) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    unreachable!("nobody read the default marketplace");
}
