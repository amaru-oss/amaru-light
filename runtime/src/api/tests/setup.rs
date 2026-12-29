//! The first setup, and what Runtime says of itself.

use super::{agents::done, *};

const INFO: &str = "/v1/info";
const SETUP: &str = "/v1/setup";

fn end(key: &str, outcome: &str) -> Request {
    let body = json!({ "idempotencyKey": key, "outcome": outcome });
    post("/v1/setup/complete", &body)
}

async fn project(router: &Router) {
    let new = json!({ "idempotencyKey": "p", "repository": "me/app", "settings": {} });
    done(router, "createProject", post("/v1/projects", &new)).await;
}

#[tokio::test]
async fn a_setup_is_needed_until_someone_ends_it() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let before = done(router, "getSetup", read(SETUP)).await;
    assert_eq!(before["needed"], true);
    // Only what failed is a problem.
    let problems = before["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{before}");
    let first = problems[0].as_str().unwrap();
    assert!(first.starts_with("Agent CLIs: there is none"), "{first}");
    assert_eq!(before.get("outcome"), None);
    let info = done(router, "getRuntimeInfo", read(INFO)).await;
    assert_eq!(info["setupNeeded"], true);

    let skipped = done(router, "completeSetup", end("a", "skipped")).await;
    assert_eq!(skipped["needed"], false);
    assert_eq!(skipped["outcome"], "skipped");
    assert!(skipped["completedAt"].is_string());
    // The first end stays.
    let again = done(router, "completeSetup", end("b", "finished")).await;
    assert_eq!(again, skipped);
    assert_eq!(done(router, "getSetup", read(SETUP)).await, skipped);
    let info = done(router, "getRuntimeInfo", read(INFO)).await;
    assert_eq!(info["setupNeeded"], false);
}

#[tokio::test]
async fn who_has_a_project_needs_no_setup() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    project(router).await;
    let found = done(router, "getSetup", read(SETUP)).await;
    let expected = json!({ "needed": false, "problems": [], "outcome": "existing" });
    assert_eq!(found, expected);
}

#[tokio::test]
async fn runtime_says_what_it_is() {
    let fixture = Fixture::new();
    let router = &fixture.real().await.router;
    let policy = json!({ "expectedRevision": 1, "policy": { "maxParallel": 7 } });
    let set = request(&Method::PUT, "/v1/policy", &policy.to_string());
    done(router, "updatePolicy", set).await;
    let info = done(router, "getRuntimeInfo", read(INFO)).await;
    assert_eq!(info["runtimeVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(info["mode"], "standalone");
    assert_eq!(info["maxParallel"], 7);
    let engine = json!({ "state": "ready", "engine": "podman", "version": "5.8.10" });
    assert_eq!(info["containerEngine"], engine);
}
