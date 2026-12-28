//! Workflows, their versions and the rows of a project.

use super::*;

const WORKFLOWS: &str = "/v1/workflows";

fn default_path() -> String {
    format!("{WORKFLOWS}/{}", graph::default_id())
}

fn read(path: &str) -> Request {
    request(&Method::GET, path, "")
}

fn put(path: &str, body: &Value) -> Request {
    request(&Method::PUT, path, &body.to_string())
}

fn post(path: &str, body: &Value) -> Request {
    request(&Method::POST, path, &body.to_string())
}

/// The path of a new workflow. Its first draft is a copy of the default.
async fn made(router: &Router, name: &str) -> String {
    let new = json!({ "idempotencyKey": name, "name": name });
    let (status, _, made) = ask(router, "createWorkflow", post(WORKFLOWS, &new)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    format!("{WORKFLOWS}/{}", made["id"].as_str().unwrap())
}

async fn graph_of(router: &Router, version: &str) -> Value {
    let (status, _, version) = ask(router, "getWorkflowVersion", read(version)).await;
    assert_eq!(status, StatusCode::OK, "{version}");
    version["graph"].clone()
}

async fn publish(router: &Router, path: &str, key: &str) -> (StatusCode, Value) {
    let publish = post(
        &format!("{path}/publish"),
        &json!({ "idempotencyKey": key }),
    );
    let (status, _, answer) = ask(router, "publishWorkflowVersion", publish).await;
    (status, answer)
}

/// The problems of a refused request.
async fn problems(router: &Router, id: &str, request: Request) -> Value {
    let (status, _, answer) = ask(router, id, request).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    answer["error"]["details"]["problems"].clone()
}

async fn save(router: &Router, path: &str, draft: &Value) -> Value {
    let save = put(&format!("{path}/draft"), draft);
    let (status, _, saved) = ask(router, "saveWorkflowDraft", save).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    saved
}

#[tokio::test]
async fn a_draft_that_cannot_run_is_saved_and_not_published() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = made(&router, "Mine").await;
    let first = format!("{path}/versions/1");
    let mut graph = graph_of(&router, &first).await;
    graph["edges"].as_array_mut().unwrap().pop();
    let draft = json!({ "expectedRevision": 1, "graph": graph, "note": "Less" });
    let saved = save(&router, &path, &draft).await;
    assert_eq!(saved["state"], "draft");
    assert_eq!(saved["note"], "Less");
    assert_ne!(saved["issues"], json!([]));
    let check = post("/v1/workflow-graphs/validate", &json!({ "graph": graph }));
    let checked = ask(&router, "validateWorkflowGraph", check).await.2;
    assert_eq!(
        checked,
        json!({ "valid": false, "issues": saved["issues"] })
    );
    let (status, refused) = publish(&router, &first, "k").await;
    assert_eq!((status, code(&refused)), (StatusCode::CONFLICT, "conflict"));

    // The refused command left its key free.
    let default = format!("{}/versions/1", default_path());
    let whole = graph_of(&router, &default).await;
    save(
        &router,
        &path,
        &json!({ "expectedRevision": 2, "graph": whole }),
    )
    .await;
    assert_eq!(publish(&router, &first, "k").await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_published_version_has_the_digest_of_its_graph() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = made(&router, "Mine").await;
    let first = format!("{path}/versions/1");
    let version = async |path: &str| ask(&router, "getWorkflowVersion", read(path)).await.2;
    let draft = version(&first).await;
    assert_eq!(
        (&draft["issues"], &draft["digest"]),
        (&json!([]), &Value::Null)
    );
    let published = publish(&router, &first, "k").await.1;
    assert_eq!(published["state"], "published");
    assert_eq!(publish(&router, &first, "k").await.1, published);
    assert_eq!(version(&first).await, published);
    // It is a copy, and the same graph has the same digest wherever it is.
    let default = version(&format!("{}/versions/1", default_path())).await;
    assert_eq!(default["graph"], published["graph"]);
    assert_eq!(default["digest"], published["digest"]);
}

#[tokio::test]
async fn a_workflow_is_changed_and_deleted() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = made(&router, "Mine").await;
    let change = json!({ "expectedRevision": 1, "name": " New ", "description": "What it does" });
    let changed = ask(&router, "updateWorkflow", put(&path, &change)).await.2;
    assert_eq!(
        (&changed["name"], &changed["revision"]),
        (&json!("New"), &json!(2))
    );
    assert_eq!(ask(&router, "getWorkflow", read(&path)).await.2, changed);
    let late = ask(&router, "updateWorkflow", put(&path, &change)).await;
    assert_eq!(late.2["error"]["details"]["currentRevision"], 2);
    let blank = put(&path, &json!({ "expectedRevision": 2, "name": " " }));
    assert_eq!(
        problems(&router, "updateWorkflow", blank).await,
        json!(["pattern@/name"])
    );

    let delete = |path: &str, revision: u32| {
        let path = format!("{path}?expectedRevision={revision}");
        ask(
            &router,
            "deleteWorkflow",
            request(&Method::DELETE, &path, ""),
        )
    };
    assert_eq!(delete(&path, 1).await.0, StatusCode::CONFLICT);
    assert_eq!(delete(&path, 2).await.0, StatusCode::NO_CONTENT);
    assert_eq!(delete(&path, 2).await.0, StatusCode::NOT_FOUND);
    assert_eq!(delete(&default_path(), 1).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_new_workflow_names_what_is_there() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let copy = |key: &str, more: &Value| {
        let mut new = json!({ "idempotencyKey": key, "name": "Copy" });
        for (key, value) in more.as_object().unwrap() {
            new[key] = value.clone();
        }
        post(WORKFLOWS, &new)
    };
    let no_project = copy("a", &json!({ "projectId": "0f" }));
    let found = problems(&router, "createWorkflow", no_project).await;
    assert_eq!(found, json!(["condition@/projectId"]));
    let no_source = copy("a", &json!({ "copyFrom": "0f" }));
    let found = problems(&router, "createWorkflow", no_source).await;
    assert_eq!(found, json!(["condition@/copyFrom"]));
    let review = format!("{:028x}", 4);
    let made = copy("a", &json!({ "copyFrom": review }));
    let made = ask(&router, "createWorkflow", made).await.2;
    let version = |id: &str| format!("{WORKFLOWS}/{id}/versions/1");
    let copied = graph_of(&router, &version(made["id"].as_str().unwrap())).await;
    assert_eq!(copied, graph_of(&router, &version(&review)).await);
}

#[tokio::test]
async fn workflows_are_listed_after_the_built_in_ones() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    made(&router, "Mine").await;
    let page = async |path: &str| ask(&router, "listWorkflows", read(path)).await.2;
    let first = page(&format!("{WORKFLOWS}?limit=8")).await;
    let built_in = first["items"].as_array().unwrap();
    assert!(built_in.iter().all(|w| w["builtin"] == true));
    let next = first["nextCursor"].as_str().unwrap();
    let last = page(&format!("{WORKFLOWS}?cursor={next}")).await;
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert_eq!(last["items"][0]["name"], "Mine");
}

#[tokio::test]
async fn versions_are_listed_from_the_newest() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = made(&router, "Mine").await;
    let first = format!("{path}/versions/1");
    assert_eq!(publish(&router, &first, "k").await.0, StatusCode::OK);
    let graph = graph_of(&router, &first).await;
    save(
        &router,
        &path,
        &json!({ "expectedRevision": 2, "graph": graph }),
    )
    .await;
    let page = async |query: &str| {
        let path = format!("{path}/versions?{query}");
        ask(&router, "listWorkflowVersions", read(&path)).await.2
    };
    let newest = page("limit=1").await;
    assert_eq!(newest["items"][0]["version"], 2);
    let next = newest["nextCursor"].as_str().unwrap();
    let older = page(&format!("cursor={next}")).await;
    assert_eq!(older["items"][0]["version"], 1);
    assert!(older["nextCursor"].is_null());
}

#[tokio::test]
async fn a_version_that_is_not_there_is_not_found() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = made(&router, "Mine").await;
    for (path, status) in [
        (
            format!("{path}/versions?cursor=bm9uZQ"),
            StatusCode::BAD_REQUEST,
        ),
        (format!("{path}/versions/two"), StatusCode::NOT_FOUND),
        (
            format!("{WORKFLOWS}/none/versions/1"),
            StatusCode::NOT_FOUND,
        ),
        (format!("{WORKFLOWS}/0f/versions"), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(send(&router, read(&path)).await.0, status, "{path}");
    }
}

/// The path of the rows of a new project.
async fn rows_of_a_project(router: &Router) -> String {
    let new = json!({ "idempotencyKey": "k", "repository": "acme/app", "settings": {} });
    let project = send(router, post("/v1/projects", &new)).await.1;
    let id = project["id"].as_str().unwrap();
    format!("/v1/projects/{id}/workflow-mappings")
}

fn set(path: &str, items: &Value) -> Request {
    put(path, &json!({ "expectedRevision": 1, "items": items }))
}

#[tokio::test]
async fn a_row_that_never_works_is_refused() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = rows_of_a_project(&router).await;
    let default = graph::default_id();
    let twice = json!([
        { "workflowId": default, "label": "Bug" },
        { "item": "issue", "workflowId": default, "label": " bug" }
    ]);
    for (items, problem) in [
        (
            json!([{ "workflowId": "0f" }]),
            "condition@/items/0/workflowId",
        ),
        (
            json!([{ "workflowId": default }, { "item": "backport", "workflowId": default }]),
            "condition@/items/1/workflowId",
        ),
        (
            json!([{ "workflowId": default, "label": " " }]),
            "pattern@/items/0/label",
        ),
        (twice, "uniqueItems@/items"),
    ] {
        let found = problems(&router, "setWorkflowMappings", set(&path, &items)).await;
        assert_eq!(found, json!([problem]));
    }
}

#[tokio::test]
async fn a_project_gives_its_items_a_workflow() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = rows_of_a_project(&router).await;
    let get = async || ask(&router, "getWorkflowMappings", read(&path)).await.2;
    assert_eq!(get().await, json!({ "revision": 1, "items": [] }));
    let (default, review) = (graph::default_id(), format!("{:028x}", 4));
    let given = json!([
        { "workflowId": default, "label": "bug" },
        { "item": "pull_request", "workflowId": review, "label": "bug" },
        { "workflowId": default }
    ]);
    let answer = ask(&router, "setWorkflowMappings", set(&path, &given))
        .await
        .2;
    assert_eq!(answer["revision"], 2, "{answer}");
    let items: Vec<_> = answer["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["item"])
        .collect();
    assert_eq!(items, ["issue", "pull_request", "issue"]);
    assert_eq!(get().await, answer);
    let late = ask(&router, "setWorkflowMappings", set(&path, &given)).await;
    assert_eq!(late.0, StatusCode::CONFLICT);
}
