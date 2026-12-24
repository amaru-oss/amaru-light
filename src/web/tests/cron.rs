use super::*;
use crate::testing::Fake;

#[tokio::test]
async fn creates_lists_and_deletes_cron_jobs() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let (status, list) = call(&app, get("/api/cron")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 0);

    let body = r#"{"name":"cleanup","schedule":"0 3 * * *","type":"shell","config":{"command":"amaru clean"}}"#;
    let (status, job) = call(&app, post("/api/cron", body)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(job["name"], "cleanup");
    assert_eq!(job["type"], "shell");
    assert_eq!(job["enabled"], true);
    assert_eq!(job["config"]["command"], "amaru clean");
    assert!(job["next_run"].as_str().unwrap().contains("T03:00:00"));
    let id = job["id"].as_i64().unwrap();

    let (status, list) = call(&app, get("/api/cron")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);

    let (status, found) = call(&app, get(&format!("/api/cron/{id}"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(found["name"], "cleanup");

    let (status, _) = call(&app, delete(&format!("/api/cron/{id}"))).await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = call(&app, get("/api/cron")).await;
    assert_eq!(list.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn updates_a_cron_job() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let body =
        r#"{"name":"sweep","schedule":"0 6 * * *","type":"shell","config":{"command":"echo hi"}}"#;
    let (_, job) = call(&app, post("/api/cron", body)).await;
    let id = job["id"].as_i64().unwrap();

    let update = r#"{"name":"renamed","schedule":"0 9 * * 1","type":"shell","config":{"command":"echo hello"},"enabled":false}"#;
    let (status, updated) = call(&app, put(&format!("/api/cron/{id}"), update)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "renamed");
    assert_eq!(updated["schedule"], "0 9 * * 1");
    assert_eq!(updated["enabled"], false);
}

/// The API once took jobs of type `workflow`, which fail at every run.
#[tokio::test]
async fn a_stored_job_nothing_runs_can_only_be_paused() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let spec = |enabled: bool| json!({"name": "old", "schedule": "0 6 * * *", "type": "workflow", "config": {}, "enabled": enabled});
    let stored = serde_json::from_value(spec(true)).unwrap();
    let id = fake.svc.store.create_cron_job(&stored).unwrap().id;
    let save = async |enabled| {
        let body = spec(enabled).to_string();
        call(&app, put(&format!("/api/cron/{id}"), &body)).await.0
    };
    assert_eq!(save(true).await, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(save(false).await, StatusCode::OK);
}

#[allow(clippy::too_many_lines)]
fn invalid_specs() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            r#"{"name":"","schedule":"0 3 * * *","type":"shell","config":{"command":"x"}}"#,
            "blank name",
        ),
        (
            r#"{"name":"x","schedule":"bad","type":"shell","config":{"command":"x"}}"#,
            "bad schedule",
        ),
        (
            r#"{"name":"x","schedule":"0 3 * * *","type":"nope","config":{}}"#,
            "bad type",
        ),
        (
            r#"{"name":"x","schedule":"0 3 * * *","type":"shell","config":{}}"#,
            "no command",
        ),
        (
            r#"{"name":"x","schedule":"0 3 * * *","type":"session","config":{}}"#,
            "no prompt",
        ),
        (
            r#"{"name":"x","schedule":"0 3 * * *","type":"session","config":{"prompt":"hi"}}"#,
            "session no repo",
        ),
        (
            r#"{"name":"x","schedule":"0 3 * * *","type":"workflow","config":{"workflow":"w1","repo":"me/app"}}"#,
            "a type nothing runs",
        ),
    ]
}

#[tokio::test]
async fn validates_cron_job_input() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    for (body, case) in invalid_specs() {
        let (status, _) = call(&app, post("/api/cron", body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{case}");
    }
}

#[tokio::test]
async fn triggers_a_job_and_views_logs() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let body = r#"{"name":"echo","schedule":"0 * * * *","type":"shell","config":{"command":"echo hello"}}"#;
    let (_, job) = call(&app, post("/api/cron", body)).await;
    let id = job["id"].as_i64().unwrap();

    let (status, triggered) = call(&app, post(&format!("/api/cron/{id}/run"), "")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(triggered["triggered"], id);

    // Give the spawned task a moment to finish.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    let (status, logs) = call(&app, get(&format!("/api/cron/{id}/logs"))).await;
    assert_eq!(status, StatusCode::OK);
    let logs = logs.as_array().unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0]["exit_code"], 0);
    assert!(logs[0]["stdout"].as_str().unwrap().contains("hello"));
}

#[tokio::test]
async fn returns_not_found_for_missing_jobs() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    for path in ["/api/cron/999", "/api/cron/999/logs"] {
        assert_eq!(
            call(&app, get(path)).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        call(&app, delete("/api/cron/999")).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, post("/api/cron/999/run", "")).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn creates_a_session_job() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    let body = r#"{"name":"triage","schedule":"0 9 * * 1","type":"session","config":{"prompt":"Review open issues","repo":"me/app"}}"#;
    let (status, job) = call(&app, post("/api/cron", body)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(job["type"], "session");
    assert_eq!(job["config"]["prompt"], "Review open issues");
    assert_eq!(job["config"]["repo"], "me/app");
}
