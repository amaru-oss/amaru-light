//! Resources and roles.

use super::*;

pub const RESOURCES: &str = "/v1/resources";
pub const ROLES: &str = "/v1/roles";

pub fn delete_at(path: &str, revision: i64) -> Request {
    let path = format!("{path}?expectedRevision={revision}");
    request(&Method::DELETE, &path, "")
}

/// The answer to a request that is done.
pub async fn done(router: &Router, id: &str, request: Request) -> Value {
    let (status, _, answer) = ask(router, id, request).await;
    assert!(status.is_success(), "{answer}");
    answer
}

pub async fn resource(router: &Router, name: &str) -> String {
    let new = json!({
        "idempotencyKey": name,
        "kind": "knowledge",
        "name": name,
        "content": "First.",
        "source": " docs/design.md ",
    });
    let made = done(router, "createResource", post(RESOURCES, &new)).await;
    assert_eq!(made["source"], "docs/design.md");
    made["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn new_content_makes_a_version() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = format!("{RESOURCES}/{}", resource(&router, "Design").await);
    let first = done(&router, "getResource", read(&path)).await;
    let change = async |body: Value| done(&router, "updateResource", put(&path, &body)).await;

    let renamed = json!({ "expectedRevision": 1, "content": "First.", "name": " Plan " });
    let renamed = change(renamed).await;
    assert_eq!(
        (&renamed["name"], &renamed["revision"]),
        (&json!("Plan"), &json!(2))
    );
    assert_eq!(
        (&renamed["version"], &renamed["digest"]),
        (&json!(1), &first["digest"])
    );

    let second = json!({ "expectedRevision": 2, "content": "Second.", "note": "Why" });
    let second = change(second).await;
    assert_eq!(
        (&second["version"], &second["name"]),
        (&json!(2), &json!("Plan"))
    );
    assert_eq!(second["source"], "docs/design.md");
    assert_ne!(second["digest"], first["digest"]);

    let moved = json!({ "expectedRevision": 3, "content": "Second.", "source": "" });
    let moved = change(moved).await;
    assert_eq!(
        (&moved["version"], &moved["source"]),
        (&json!(3), &Value::Null)
    );
    assert_eq!(done(&router, "getResource", read(&path)).await, moved);
}

#[tokio::test]
async fn earlier_contents_stay_readable() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = format!("{RESOURCES}/{}", resource(&router, "Design").await);
    let second = json!({ "expectedRevision": 1, "content": "Second.", "note": "Why" });
    done(&router, "updateResource", put(&path, &second)).await;
    let page = async |query: &str| {
        let path = format!("{path}/versions?{query}");
        done(&router, "listResourceVersions", read(&path)).await
    };
    let newest = page("limit=1").await;
    assert_eq!(newest["items"][0]["content"], "Second.");
    assert_eq!(newest["items"][0]["note"], "Why");
    let next = newest["nextCursor"].as_str().unwrap();
    let older = page(&format!("cursor={next}")).await;
    assert_eq!(older["items"].as_array().unwrap().len(), 1);
    assert_eq!(older["items"][0]["content"], "First.");
    assert_eq!(older["items"][0]["source"], "docs/design.md");
    assert!(older["nextCursor"].is_null());
}

#[tokio::test]
async fn a_source_is_in_the_repository_or_on_the_web() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    for (source, fits) in [
        ("https://example.org/design", true),
        ("docs/design.md", true),
        ("http://example.org/design", false),
        ("/etc/passwd", false),
        ("docs/../../key", false),
        ("git@example.org:a/b", false),
    ] {
        let new = json!({
            "idempotencyKey": source,
            "kind": "knowledge",
            "name": "Design",
            "content": "",
            "source": source,
        });
        let new = post(RESOURCES, &new);
        if fits {
            done(&router, "createResource", new).await;
        } else {
            let found = problems(&router, "createResource", new).await;
            assert_eq!(found, json!(["pattern@/source"]), "{source}");
        }
    }
}

#[tokio::test]
async fn only_a_knowledge_base_has_a_source() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    for kind in ["skill", "instructions", "playbook"] {
        let mut new = json!({
            "idempotencyKey": kind,
            "kind": kind,
            "name": kind,
            "content": "",
            "source": "docs/a.md",
        });
        let found = problems(&router, "createResource", post(RESOURCES, &new)).await;
        assert_eq!(found, json!(["condition@/source"]));
        new.as_object_mut().unwrap().remove("source");
        let made = done(&router, "createResource", post(RESOURCES, &new)).await;
        let path = format!("{RESOURCES}/{}", made["id"].as_str().unwrap());
        let change = json!({ "expectedRevision": 1, "content": "", "source": "docs/a.md" });
        let found = problems(&router, "updateResource", put(&path, &change)).await;
        assert_eq!(found, json!(["condition@/source"]));
        assert_eq!(done(&router, "getResource", read(&path)).await, made);
    }
}

#[tokio::test]
async fn a_text_has_no_nul() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let resource = json!({
        "idempotencyKey": "k",
        "kind": "skill",
        "name": "Design",
        "content": "a\0b",
    });
    let found = problems(&router, "createResource", post(RESOURCES, &resource)).await;
    assert_eq!(found, json!(["pattern@/content"]));
    let role = json!({
        "idempotencyKey": "k",
        "name": "Reviewer",
        "evaluation": { "quality": ["Fine", "a\0b"] },
    });
    let found = problems(&router, "createRole", post(ROLES, &role)).await;
    assert_eq!(found, json!(["pattern@/evaluation/quality/1"]));
    let named = json!({ "idempotencyKey": "k", "na\0me": "Reviewer" });
    let found = problems(&router, "createRole", post(ROLES, &named)).await;
    assert_eq!(found, json!(["pattern@/"]));
}

/// A role with every field that the contract has for it.
fn whole(resource: &str) -> Value {
    json!({
        "idempotencyKey": "k",
        "name": "Reviewer",
        "description": "Reviews.",
        "responsibilities": ["Read it all"],
        "outcomes": ["A decision"],
        "boundaries": ["Does not merge"],
        "instructions": "Start with the tests.",
        "guidelines": "Be kind.",
        "principles": "Keep it small.",
        "abilities": ["Read the CI logs"],
        "capabilities": ["repository.read"],
        "files": "read_only",
        "commands": "project_checks",
        "constraints": ["Keep the API"],
        "approvals": ["A new dependency"],
        "evaluation": {
            "quality": ["Names a file"],
            "deliverables": ["The review"],
            "review": ["No guesses"],
            "success": ["It helps"]
        },
        "resourceIds": [resource],
        "mcpServerIds": []
    })
}

#[tokio::test]
async fn nothing_of_a_role_is_lost() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let resource = resource(&router, "Design").await;
    let mut new = whole(&resource);
    let made = done(&router, "createRole", post(ROLES, &new)).await;
    let path = format!("{ROLES}/{}", made["id"].as_str().unwrap());
    assert_eq!(done(&router, "getRole", read(&path)).await, made);
    assert_eq!(
        (&made["builtin"], &made["revision"]),
        (&json!(false), &json!(1))
    );
    let given = new.as_object_mut().unwrap();
    given.remove("idempotencyKey");
    // An empty list and none are the same.
    given.remove("mcpServerIds");
    for (key, value) in given {
        assert_eq!(made[key.as_str()], *value, "{key}");
    }

    // A change says everything: what it leaves out is gone.
    let change = json!({ "expectedRevision": 1, "name": " Critic " });
    let changed = done(&router, "updateRole", put(&path, &change)).await;
    assert_eq!(
        (&changed["name"], &changed["revision"]),
        (&json!("Critic"), &json!(2))
    );
    assert!(changed["instructions"].is_null());
    let (status, _, _) = ask(&router, "updateRole", put(&path, &change)).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_role_starts_with_what_amaru_light_has() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let roles = done(&router, "listRoles", read(ROLES)).await;
    let roles = roles["items"].as_array().unwrap();
    let light = include_str!("../../../../src/agents.rs");
    assert_eq!(roles.len(), 8);
    assert!(light.contains("BUILT_IN_ROLES: [(&str, &str); 8]"));
    for role in roles {
        assert_eq!(role["builtin"], true);
        for key in ["name", "description"] {
            let text = role[key].to_string();
            assert!(light.contains(&text), "{text}");
        }
    }
}

#[tokio::test]
async fn a_role_names_what_is_there() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let resource = resource(&router, "Design").await;
    for (field, value, problem) in [
        ("name", json!(" "), "pattern@/name"),
        (
            "resourceIds",
            json!([resource, "0f"]),
            "condition@/resourceIds/1",
        ),
        (
            "resourceIds",
            json!([resource, resource]),
            "uniqueItems@/resourceIds",
        ),
        ("mcpServerIds", json!(["m"]), "condition@/mcpServerIds/0"),
    ] {
        let mut role = whole(&resource);
        role[field] = value;
        let found = problems(&router, "createRole", post(ROLES, &role)).await;
        assert_eq!(found, json!([problem]));
    }
    // None of them was made, and their key is free.
    done(&router, "createRole", post(ROLES, &whole(&resource))).await;
}

#[tokio::test]
async fn a_resource_in_use_stays() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let resource = resource(&router, "Design").await;
    let made = done(&router, "createRole", post(ROLES, &whole(&resource))).await;
    let path = format!("{ROLES}/{}", made["id"].as_str().unwrap());
    let last = done(&router, "listRoles", read(&format!("{ROLES}?limit=9"))).await;
    assert_eq!(last["items"].as_array().unwrap().len(), 9);
    assert!(last["nextCursor"].is_null());

    let used = format!("{RESOURCES}/{resource}");
    let (status, _, _) = ask(&router, "deleteResource", delete_at(&used, 1)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    done(&router, "deleteRole", delete_at(&path, 1)).await;
    done(&router, "deleteResource", delete_at(&used, 1)).await;
    let list = done(&router, "listResources", read(RESOURCES)).await;
    assert_eq!(list["items"], json!([]));
}

/// The largest role of the contract fits in a request.
#[tokio::test]
async fn a_large_role_fits() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let mut role = json!({ "idempotencyKey": "k", "name": "Reviewer" });
    for field in ["instructions", "guidelines", "principles"] {
        role[field] = json!("\u{e9}".repeat(262_144));
    }
    done(&router, "createRole", post(ROLES, &role)).await;
}
