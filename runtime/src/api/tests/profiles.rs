//! Profiles.

use super::{
    accounts::{ACCOUNTS, DRIVERS, PROJECTS, account, add_driver, add_project, conflict, id_of},
    agents::{RESOURCES, ROLES, delete_at, done, resource},
    *,
};

const PROFILES: &str = "/v1/profiles";

/// The records that a profile names.
struct Named {
    role: String,
    driver: String,
    account: String,
    resource: String,
    project: String,
}

impl Named {
    async fn new(router: &Router) -> Self {
        let role = json!({ "idempotencyKey": "k", "name": "Developer" });
        let driver = add_driver(router, "claude").await;
        let new = post(ACCOUNTS, &account("Work", &driver));
        Self {
            role: id_of(&done(router, "createRole", post(ROLES, &role)).await),
            account: id_of(&done(router, "createAccount", new).await),
            resource: resource(router, "Design").await,
            project: add_project(router, "app").await,
            driver,
        }
    }

    /// A profile with every field that the contract has for it.
    fn whole(&self) -> Value {
        json!({
            "idempotencyKey": "k",
            "name": " Fast ",
            "roleId": self.role,
            "driverId": self.driver,
            "model": " claude-opus-5-6[1m] ",
            "reasoningEffort": "high",
            "accountId": self.account,
            "resources": [
                { "id": self.resource, "enabled": true },
                { "id": self.resource, "enabled": false, "projectId": self.project }
            ],
            "mcpServers": []
        })
    }
}

/// `new` as a change of what is at `revision`.
fn change(new: &Value, revision: i64) -> Value {
    let mut change = new.clone();
    change.as_object_mut().unwrap().remove("idempotencyKey");
    change["expectedRevision"] = json!(revision);
    change
}

#[tokio::test]
async fn nothing_of_a_profile_is_lost() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let new = Named::new(&router).await.whole();
    let made = done(&router, "createProfile", post(PROFILES, &new)).await;
    for key in [
        "roleId",
        "driverId",
        "reasoningEffort",
        "accountId",
        "resources",
    ] {
        assert_eq!(made[key], new[key], "{key}");
    }
    assert_eq!(
        (&made["name"], &made["model"], &made["revision"]),
        (&json!("Fast"), &json!("claude-opus-5-6[1m]"), &json!(1))
    );
    let again = done(&router, "createProfile", post(PROFILES, &new)).await;
    assert_eq!(again, made);
    let path = format!("{PROFILES}/{}", id_of(&made));
    assert_eq!(done(&router, "getProfile", read(&path)).await, made);
    let list = done(&router, "listProfiles", read(PROFILES)).await;
    assert_eq!(list["items"], json!([made]));
}

/// What a change leaves out is gone.
#[tokio::test]
async fn a_change_of_a_profile_is_whole() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let named = Named::new(&router).await;
    let new = named.whole();
    let made = done(&router, "createProfile", post(PROFILES, &new)).await;
    let path = format!("{PROFILES}/{}", id_of(&made));
    let bare = json!({
        "expectedRevision": 1, "name": "Bare", "roleId": named.role, "driverId": named.driver
    });
    let changed = done(&router, "updateProfile", put(&path, &bare)).await;
    assert_eq!(changed["revision"], 2);
    for key in ["model", "reasoningEffort", "accountId"] {
        assert!(changed[key].is_null(), "{key}");
    }
    assert_eq!(done(&router, "getProfile", read(&path)).await, changed);
    conflict(&router, "updateProfile", put(&path, &bare)).await;
    conflict(&router, "deleteProfile", delete_at(&path, 1)).await;

    // It names none of these any more.
    let account = format!("{ACCOUNTS}/{}", named.account);
    done(&router, "deleteAccount", delete_at(&account, 1)).await;
    let resource = format!("{RESOURCES}/{}", named.resource);
    done(&router, "deleteResource", delete_at(&resource, 1)).await;
    let project = format!("{PROJECTS}/{}", named.project);
    done(&router, "deleteProject", delete_at(&project, 1)).await;
}

/// Assert that a profile with this in place of what `whole` has is refused, new
/// or as a change, for `problem`.
async fn is_refused(router: &Router, whole: &Value, field: &str, value: Value, problem: &str) {
    let mut new = whole.clone();
    new["idempotencyKey"] = json!("other");
    new[field] = value;
    let found = problems(router, "createProfile", post(PROFILES, &new)).await;
    assert_eq!(found, json!([problem]));
    let made = done(router, "listProfiles", read(PROFILES)).await;
    let path = format!("{PROFILES}/{}", id_of(&made["items"][0]));
    let change = put(&path, &change(&new, 1));
    let found = problems(router, "updateProfile", change).await;
    assert_eq!(found, json!([problem]));
}

#[tokio::test]
async fn a_profile_names_what_is_there() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let whole = Named::new(&router).await.whole();
    let made = done(&router, "createProfile", post(PROFILES, &whole)).await;
    let other = add_driver(&router, "other").await;
    for (field, value, problem) in [
        ("name", " ", "pattern@/name"),
        ("roleId", "0f", "condition@/roleId"),
        ("driverId", "0f", "condition@/driverId"),
        // It is there, and the account signs in to another one.
        ("driverId", &other, "condition@/accountId"),
        ("accountId", "0f", "condition@/accountId"),
    ] {
        is_refused(&router, &whole, field, json!(value), problem).await;
    }
    let list = done(&router, "listProfiles", read(PROFILES)).await;
    assert_eq!(list["items"], json!([made]));
}

#[tokio::test]
async fn a_profile_chooses_what_is_there_once() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let named = Named::new(&router).await;
    let whole = named.whole();
    done(&router, "createProfile", post(PROFILES, &whole)).await;
    let one = json!({ "id": named.resource, "enabled": true });
    let lost = json!({ "id": named.resource, "enabled": true, "projectId": "0f" });
    let gone = json!({ "id": "0f", "enabled": true });
    for (chosen, problem) in [
        (json!([one, gone]), "condition@/resources/1/id"),
        (json!([one, lost]), "condition@/resources/1/projectId"),
        (json!([one, one]), "uniqueItems@/resources"),
    ] {
        is_refused(&router, &whole, "resources", chosen, problem).await;
    }
    let servers = json!([gone]);
    is_refused(
        &router,
        &whole,
        "mcpServers",
        servers,
        "condition@/mcpServers/0/id",
    )
    .await;
}

/// A CLI gets the model as an argument.
#[tokio::test]
async fn a_model_is_no_other_argument() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let mut new = Named::new(&router).await.whole();
    new["model"] = json!("qwen2.5-coder@q4_k_m");
    done(&router, "createProfile", post(PROFILES, &new)).await;
    new["idempotencyKey"] = json!("other");
    for model in [" ", "--dangerous", " -c", "a b", "a;b", "a\nb"] {
        new["model"] = json!(model);
        let found = problems(&router, "createProfile", post(PROFILES, &new)).await;
        assert_eq!(found, json!(["pattern@/model"]), "{model}");
    }
}

#[tokio::test]
async fn what_a_profile_names_stays() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let named = Named::new(&router).await;
    let made = post(PROFILES, &named.whole());
    let made = done(&router, "createProfile", made).await;
    let all = [
        ("deleteProject", format!("{PROJECTS}/{}", named.project)),
        ("deleteResource", format!("{RESOURCES}/{}", named.resource)),
        ("deleteRole", format!("{ROLES}/{}", named.role)),
        ("deleteAccount", format!("{ACCOUNTS}/{}", named.account)),
    ];
    for (id, path) in &all {
        let why = conflict(&router, id, delete_at(path, 1)).await;
        assert!(why.contains("a profile"), "{id}: {why}");
    }
    let path = format!("{PROFILES}/{}", id_of(&made));
    done(&router, "deleteProfile", delete_at(&path, 1)).await;
    for (id, path) in &all {
        done(&router, id, delete_at(path, 1)).await;
    }
}

#[tokio::test]
async fn a_driver_with_a_profile_stays() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let named = Named::new(&router).await;
    let mut new = named.whole();
    new.as_object_mut().unwrap().remove("accountId");
    let made = done(&router, "createProfile", post(PROFILES, &new)).await;
    let account = format!("{ACCOUNTS}/{}", named.account);
    done(&router, "deleteAccount", delete_at(&account, 1)).await;
    let driver = format!("{DRIVERS}/{}", named.driver);
    let why = conflict(&router, "deleteAgentDriver", delete_at(&driver, 1)).await;
    assert!(why.contains("a profile"), "{why}");
    // Its model is one of the CLI that the driver is for.
    let other = put(
        &driver,
        &json!({ "expectedRevision": 1, "driver": "opencode" }),
    );
    let why = conflict(&router, "updateAgentDriver", other).await;
    assert!(why.contains("a profile"), "{why}");
    let path = format!("{PROFILES}/{}", id_of(&made));
    done(&router, "deleteProfile", delete_at(&path, 1)).await;
    done(&router, "deleteAgentDriver", delete_at(&driver, 1)).await;
}
