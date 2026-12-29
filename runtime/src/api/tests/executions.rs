//! Executions. Nothing starts or runs one over the API yet, so the tests do
//! that past it.

use super::*;
use crate::domain::{Execution, Executions, Kept, Pinned, Signal};
use amaru_workflow::{
    model::Graph,
    plan::{Outcome, OutcomeKind},
};
use chrono::DateTime;

const EXECUTIONS: &str = "/v1/executions";

/// One agent, and nothing for when it is blocked.
const GRAPH: &str = r#"{
    "schemaVersion": 1, "start": "work",
    "nodes": [
        {"id": "work", "name": "Work", "kind": "agent", "contract": {"objective": "Do it"}},
        {"id": "bad", "name": "Bad", "kind": "terminal", "result": "failure"},
        {"id": "good", "name": "Good", "kind": "terminal", "result": "success"}
    ],
    "edges": [
        {"id": "1", "from": "work", "to": "good", "on": "completed"},
        {"id": "2", "from": "work", "to": "bad", "on": "failed"}
    ]
}"#;

async fn project(router: &Router, repository: &str) -> String {
    let new = json!({ "idempotencyKey": repository, "repository": repository, "settings": {} });
    let made = ask(router, "createProject", post("/v1/projects", &new)).await;
    assert_eq!(made.0, StatusCode::CREATED, "{}", made.2);
    made.2["id"].as_str().unwrap().to_owned()
}

async fn start(db: &Database, project: &str, ticket: &str) -> String {
    let digest = format!("sha256:{}", "a".repeat(64));
    let with = Pinned {
        project,
        ticket,
        workflow: "0a",
        version: 3,
        graph: GRAPH,
        graph_digest: &digest,
        published_at: DateTime::UNIX_EPOCH,
        settings: "{}",
        settings_digest: &digest,
    };
    let id = Executions::start(db, with, &graph::stored).await.unwrap();
    // The ids of one millisecond have no order.
    tokio::time::sleep(Duration::from_millis(2)).await;
    id
}

/// Runtime with one Execution.
async fn begun(fixture: &Fixture) -> (Router, Database, String) {
    let Started {
        router, database, ..
    } = fixture.real().await;
    let project = project(&router, "acme/app").await;
    let id = start(&database, &project, "t1").await;
    (router, database, id)
}

/// Say `signals` about the last attempt.
async fn say(db: &Database, id: &str, signals: &[Signal]) -> Kept {
    let change = |graph: &Graph, it: &mut Execution| {
        let last = it.attempts.last().unwrap().number;
        for signal in signals {
            it.take(graph, last, signal.clone()).unwrap();
        }
        Ok(())
    };
    let kept = Executions::change(db, id, &graph::stored, &change).await;
    kept.unwrap()
}

fn end(kind: OutcomeKind, summary: &str) -> Signal {
    Signal::End(Box::new(Outcome {
        summary: summary.into(),
        ..Outcome::of(kind)
    }))
}

async fn one(router: &Router, id: &str) -> Value {
    let (status, _, one) = ask(router, "getExecution", read(&format!("{EXECUTIONS}/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "{one}");
    one
}

fn states(execution: &Value) -> Vec<&str> {
    let steps = execution["steps"].as_array().unwrap().iter();
    steps.map(|step| step["state"].as_str().unwrap()).collect()
}

async fn command(router: &Router, id: &str, path: &str, key: &str) -> (StatusCode, Value) {
    let command = post(
        &format!("{EXECUTIONS}/{path}"),
        &json!({ "idempotencyKey": key }),
    );
    let (status, _, answer) = ask(router, id, command).await;
    (status, answer)
}

#[tokio::test]
async fn one_says_how_far_it_is() {
    let fixture = Fixture::new();
    let (router, db, id) = begun(&fixture).await;
    let new = one(&router, &id).await;
    assert_eq!(new["state"], "queued");
    assert_eq!(states(&new), ["queued", "pending", "pending"]);
    say(&db, &id, &[Signal::Lease, Signal::Begin]).await;
    assert_eq!(states(&one(&router, &id).await)[0], "running");
    say(&db, &id, &[end(OutcomeKind::Failed, "No tests ran")]).await;
    let over = one(&router, &id).await;
    assert_eq!(over["state"], "failed");
    assert_eq!(over["stopping"], false);
    assert_eq!(states(&over), ["failed", "succeeded", "pending"]);
    let of_work = attempts(&router, &id, "").await;
    assert_eq!(of_work["items"].as_array().unwrap().len(), 1);
    assert_eq!(over["steps"][0]["error"]["message"], "No tests ran");
    assert!(over["error"]["message"].is_string());
}

#[tokio::test]
async fn one_has_the_version_that_it_runs() {
    let fixture = Fixture::new();
    let (router, _, id) = begun(&fixture).await;
    let path = format!("{EXECUTIONS}/{id}/workflow");
    let version = ask(&router, "getExecutionWorkflow", read(&path)).await.2;
    assert_eq!(
        (&version["workflowId"], &version["version"]),
        (&json!("0a"), &json!(3))
    );
    let graph: Value = serde_json::from_str(GRAPH).unwrap();
    assert_eq!(version["graph"], graph);
}

async fn listed(router: &Router, query: &str) -> Value {
    let path = format!("{EXECUTIONS}?{query}");
    let (status, _, list) = ask(router, "listExecutions", read(&path)).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list
}

fn ids(list: &Value) -> Vec<&str> {
    let items = list["items"].as_array().unwrap().iter();
    items.map(|one| one["id"].as_str().unwrap()).collect()
}

/// The first Execution, a second one that runs, and one of another project.
async fn three(fixture: &Fixture) -> (Router, String, [String; 3]) {
    let (router, db, first) = begun(fixture).await;
    let app = one(&router, &first).await["projectId"].clone();
    let app = app.as_str().unwrap().to_owned();
    let second = start(&db, &app, "t2").await;
    let other = project(&router, "acme/other").await;
    let third = start(&db, &other, "t3").await;
    say(&db, &second, &[Signal::Lease]).await;
    (router, app, [first, second, third])
}

#[tokio::test]
async fn a_list_has_the_newest_first_in_pages() {
    let fixture = Fixture::new();
    let (router, _, [first, second, third]) = three(&fixture).await;
    let page = listed(&router, "limit=2").await;
    assert_eq!(ids(&page), [&*third, &*second]);
    let next = page["nextCursor"].as_str().unwrap();
    let rest = listed(&router, &format!("limit=2&cursor={next}")).await;
    assert_eq!(ids(&rest), [&*first]);
    assert!(rest["nextCursor"].is_null() && rest["items"][0]["steps"].is_null());
}

#[tokio::test]
async fn a_list_has_only_what_was_asked_for() {
    let fixture = Fixture::new();
    let (router, app, [first, second, third]) = three(&fixture).await;
    for (query, expected) in [
        (format!("projectId={app}"), vec![&second, &first]),
        ("ticketId=t3".to_owned(), vec![&third]),
        ("state=running".to_owned(), vec![&second]),
        (
            "state=queued&state=running".to_owned(),
            vec![&third, &second, &first],
        ),
        ("state=failed".to_owned(), vec![]),
    ] {
        assert_eq!(ids(&listed(&router, &query).await), expected, "{query}");
    }
    for wrong in ["state=done", "projectId=%00", "ticketId=%00"] {
        let request = read(&format!("{EXECUTIONS}?{wrong}"));
        problems(&router, "listExecutions", request).await;
    }
}

#[tokio::test]
async fn a_cancelled_one_waits_for_what_runs() {
    let fixture = Fixture::new();
    let (router, db, id) = begun(&fixture).await;
    say(&db, &id, &[Signal::Lease, Signal::Begin]).await;
    let path = format!("{id}/cancel");
    let (status, first) = command(&router, "cancelExecution", &path, "k").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{first}");
    assert_eq!(
        (&first["state"], &first["stopping"]),
        (&json!("running"), &json!(true))
    );
    say(&db, &id, &[Signal::Interrupt]).await;
    let over = one(&router, &id).await;
    assert_eq!(
        (&over["state"], &over["stopping"]),
        (&json!("cancelled"), &json!(false))
    );
    // The same command again gets the first answer, another one is too late.
    assert_eq!(
        command(&router, "cancelExecution", &path, "k").await.1,
        first
    );
    let (status, late) = command(&router, "cancelExecution", &path, "other").await;
    assert_eq!((status, code(&late)), (StatusCode::CONFLICT, "conflict"));
}

async fn attempts(router: &Router, id: &str, query: &str) -> Value {
    let path = format!("{EXECUTIONS}/{id}/steps/work/attempts?{query}");
    let (status, _, list) = ask(router, "listStepAttempts", read(&path)).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list
}

async fn retry(router: &Router, id: &str, key: &str) -> (StatusCode, Value) {
    let path = format!("{id}/steps/work/retry");
    command(router, "retryStep", &path, key).await
}

/// Both ways to stop: an ending that no edge takes, and one that nobody knows.
#[tokio::test]
async fn a_stopped_step_runs_again_as_a_new_attempt() {
    let fixture = Fixture::new();
    let (router, db, id) = begun(&fixture).await;
    assert_eq!(retry(&router, &id, "early").await.0, StatusCode::CONFLICT);
    let blocked = end(OutcomeKind::Blocked, "Which one?");
    say(&db, &id, &[Signal::Lease, Signal::Begin, blocked]).await;
    assert_eq!(one(&router, &id).await["state"], "waiting");
    let (status, again) = retry(&router, &id, "one").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{again}");
    assert_eq!(again["state"], "running");
    assert_eq!(again["steps"][0]["attempt"], 2);
    say(&db, &id, &[Signal::Lease, Signal::Begin, Signal::TimeOut]).await;
    assert_eq!(states(&one(&router, &id).await)[0], "timed_out");
    let again = retry(&router, &id, "two").await.1;
    assert_eq!(again["steps"][0]["attempt"], 3);
    has_three_attempts(&router, &id).await;
}

#[tokio::test]
async fn a_step_of_a_cancelled_execution_does_not_run_again() {
    let fixture = Fixture::new();
    let (router, db, id) = begun(&fixture).await;
    let blocked = end(OutcomeKind::Blocked, "Which one?");
    say(&db, &id, &[Signal::Lease, Signal::Begin, blocked]).await;
    let path = format!("{id}/cancel");
    let cancelled = command(&router, "cancelExecution", &path, "k").await.1;
    assert_eq!(cancelled["state"], "cancelled");
    assert_eq!(retry(&router, &id, "late").await.0, StatusCode::CONFLICT);
    assert_eq!(one(&router, &id).await, cancelled);
}

async fn has_three_attempts(router: &Router, id: &str) {
    let page = attempts(router, id, "limit=2").await;
    let all = page["items"].as_array().unwrap();
    assert_eq!(all[0]["outcome"]["summary"], "Which one?");
    assert_eq!(all[0]["state"], "failed");
    assert_eq!(all[1]["state"], "cancelled");
    assert!(all[0]["error"].is_object() && all[1]["error"].is_null());
    let next = page["nextCursor"].as_str().unwrap();
    let rest = attempts(router, id, &format!("cursor={next}")).await;
    assert_eq!(rest["items"].as_array().unwrap().len(), 1);
    assert_eq!(rest["items"][0]["attempt"], 3);
    // The cursor of another list: it has no number in it.
    let path = format!("{EXECUTIONS}/{id}/steps/work/attempts?cursor=MDFK");
    let found = problems(router, "listStepAttempts", read(&path)).await;
    assert_eq!(found, json!(["cursor"]));
}

#[tokio::test]
async fn what_is_not_there_is_not_found() {
    let fixture = Fixture::new();
    let (router, _, id) = begun(&fixture).await;
    for (operation, path) in [
        ("getExecution", "nobody".to_owned()),
        ("getExecutionWorkflow", "nobody/workflow".to_owned()),
        ("listStepAttempts", format!("{id}/steps/other/attempts")),
        ("listStepAttempts", "nobody/steps/work/attempts".to_owned()),
    ] {
        let request = read(&format!("{EXECUTIONS}/{path}"));
        let status = ask(&router, operation, request).await.0;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    for (operation, path) in [
        ("cancelExecution", "nobody/cancel".to_owned()),
        ("retryStep", format!("{id}/steps/other/retry")),
        ("retryStep", format!("{id}/steps/good/retry")),
    ] {
        let status = command(&router, operation, &path, &path).await.0;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn long_errors_are_cut() {
    let fixture = Fixture::new();
    let (router, db, id) = begun(&fixture).await;
    let mut long = Outcome::of(OutcomeKind::Failed);
    long.error = Some("é".repeat(20_001));
    let end = Signal::End(Box::new(long));
    say(&db, &id, &[Signal::Lease, Signal::Begin, end]).await;
    let step = one(&router, &id).await["steps"][0].clone();
    let attempt = attempts(&router, &id, "").await["items"][0].clone();
    for shown in [step, attempt] {
        let message = shown["error"]["message"].as_str().unwrap();
        assert_eq!(message.chars().count(), 20_000);
    }
}

/// The longest texts that a Step can leave still fit the contract.
#[tokio::test]
async fn long_results_are_cut_to_the_contract() {
    let fixture = Fixture::new();
    let (router, db, id) = begun(&fixture).await;
    let mut long = Outcome::of(OutcomeKind::Completed);
    long.summary = "é".repeat(20_001);
    long.files = vec!["f".repeat(1001); 1001];
    long.files.push(String::new());
    long.outputs = (0..51).map(|n| (n.to_string(), json!(n))).collect();
    say(
        &db,
        &id,
        &[Signal::Lease, Signal::Begin, Signal::End(Box::new(long))],
    )
    .await;
    let list = attempts(&router, &id, "").await;
    let outcome = &list["items"][0]["outcome"];
    assert_eq!(outcome["files"].as_array().unwrap().len(), 1000);
    assert_eq!(outcome["outputs"].as_object().unwrap().len(), 50);
    assert_eq!(outcome["summary"].as_str().unwrap().chars().count(), 20_000);
}
