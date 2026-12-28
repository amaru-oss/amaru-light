//! Projects and workflows that name profiles, and the accounts of those.

use super::{
    accounts::{ACCOUNTS, DRIVERS, PROJECTS, account, add_driver, add_project, conflict, id_of},
    agents::{ROLES, delete_at, done},
    *,
};

const PROFILES: &str = "/v1/profiles";
const WORKFLOWS: &str = "/v1/workflows";

/// Add a profile, and the driver that it runs on when there is none yet.
pub async fn add_profile(router: &Router, name: &str) -> String {
    let drivers = done(router, "listAgentDrivers", read(DRIVERS)).await;
    let driver = match drivers["items"].as_array().unwrap().first() {
        Some(driver) => id_of(driver),
        None => add_driver(router, "claude").await,
    };
    let role = &done(router, "listRoles", read(ROLES)).await["items"][0];
    let new = json!({
        "idempotencyKey": name, "name": name, "roleId": role["id"], "driverId": driver
    });
    id_of(&done(router, "createProfile", post(PROFILES, &new)).await)
}

fn settings(settings: &Value, revision: i64) -> Value {
    json!({ "expectedRevision": revision, "settings": settings })
}

/// Everywhere that a project can name a profile.
fn places(id: &str) -> [(Value, &'static str); 5] {
    [
        (json!({ "defaultProfileId": id }), "/defaultProfileId"),
        (
            json!({ "review": { "reviewerProfileId": id } }),
            "/review/reviewerProfileId",
        ),
        (
            json!({ "effort": { "triageProfileId": id } }),
            "/effort/triageProfileId",
        ),
        (
            json!({ "effort": { "profiles": [
                { "phase": "plan", "level": "max", "profileId": id }
            ] } }),
            "/effort/profiles/0/profileId",
        ),
        (
            json!({ "pullRequestReview": { "reviewerProfileIds": [id] } }),
            "/pullRequestReview/reviewerProfileIds/0",
        ),
    ]
}

#[tokio::test]
async fn a_project_names_profiles_that_are_there() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = format!("{PROJECTS}/{}", add_project(&router, "app").await);
    for (given, place) in places("0f") {
        let problem = json!([format!("condition@/settings{place}")]);
        let new = json!({ "idempotencyKey": "k", "repository": "me/new", "settings": given });
        let found = problems(&router, "createProject", post(PROJECTS, &new)).await;
        assert_eq!(found, problem);
        let change = put(&path, &settings(&given, 1));
        let found = problems(&router, "updateProject", change).await;
        assert_eq!(found, problem);
    }
}

/// The place is the one of the profile that is not there.
#[tokio::test]
async fn the_one_of_several_that_is_not_there_is_named() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let id = add_profile(&router, "one").await;
    let given = json!({
        "defaultProfileId": id, "pullRequestReview": { "reviewerProfileIds": [id, "0f"] }
    });
    let new = json!({ "idempotencyKey": "k", "repository": "me/new", "settings": given });
    let found = problems(&router, "createProject", post(PROJECTS, &new)).await;
    let problem = "condition@/settings/pullRequestReview/reviewerProfileIds/1";
    assert_eq!(found, json!([problem]));
}

#[tokio::test]
async fn a_profile_that_a_project_names_stays() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let path = format!("{PROJECTS}/{}", add_project(&router, "app").await);
    let id = add_profile(&router, "one").await;
    let profile = format!("{PROFILES}/{id}");
    for (revision, (given, _)) in (1..).zip(places(&id)) {
        let change = put(&path, &settings(&given, revision));
        done(&router, "updateProject", change).await;
        let why = conflict(&router, "deleteProfile", delete_at(&profile, 1)).await;
        assert!(why.contains("a project"), "{why}");
    }
    let change = put(&path, &settings(&json!({}), 6));
    done(&router, "updateProject", change).await;
    done(&router, "deleteProfile", delete_at(&profile, 1)).await;

    // The deletion of the project frees a profile too.
    let id = add_profile(&router, "two").await;
    let given = settings(&json!({ "defaultProfileId": id }), 7);
    done(&router, "updateProject", put(&path, &given)).await;
    done(&router, "deleteProject", delete_at(&path, 8)).await;
    let profile = format!("{PROFILES}/{id}");
    done(&router, "deleteProfile", delete_at(&profile, 1)).await;
}

/// Two projects, and a profile with an account.
struct Limited {
    router: Router,
    app: String,
    other: String,
    account: String,
    profile: String,
    /// The profile without its key and its account.
    text: Value,
}

impl Limited {
    async fn new(router: Router) -> Self {
        let driver = add_driver(&router, "claude").await;
        let made = post(ACCOUNTS, &account("Work", &driver));
        let made = id_of(&done(&router, "createAccount", made).await);
        let profile = add_profile(&router, "one").await;
        let role = &done(&router, "listRoles", read(ROLES)).await["items"][0];
        Self {
            app: add_project(&router, "app").await,
            other: add_project(&router, "other").await,
            account: made,
            text: json!({ "name": "one", "roleId": role["id"], "driverId": driver }),
            profile,
            router,
        }
    }

    /// Change a record from the revision that it is at.
    async fn change(&self, operation: &str, path: &str, change: &Value) -> (StatusCode, Value) {
        let get = operation.replace("update", "get");
        let mut change = change.clone();
        change["expectedRevision"] = done(&self.router, &get, read(path)).await["revision"].clone();
        let answer = ask(&self.router, operation, put(path, &change)).await;
        (answer.0, answer.2)
    }

    async fn limit(&self, projects: &[&str]) -> (StatusCode, Value) {
        let path = format!("{ACCOUNTS}/{}", self.account);
        let limit = json!({ "projectIds": projects });
        self.change("updateAccount", &path, &limit).await
    }

    /// Give the profile the account, or none.
    async fn sign_in(&self, account: Option<&str>) -> (StatusCode, Value) {
        let path = format!("{PROFILES}/{}", self.profile);
        let mut text = self.text.clone();
        if let Some(account) = account {
            text["accountId"] = json!(account);
        }
        self.change("updateProfile", &path, &text).await
    }

    /// Make `app` name the profile, or nothing.
    async fn name(&self, names: bool, only_own: bool) -> (StatusCode, Value) {
        let path = format!("{PROJECTS}/{}", self.app);
        let mut given = json!({ "projectAccountsOnly": only_own });
        if names {
            given["defaultProfileId"] = json!(self.profile);
        }
        let change = json!({ "settings": given });
        self.change("updateProject", &path, &change).await
    }
}

/// The table of Amaru Light, `Services::account_refusal`.
#[tokio::test]
async fn an_account_is_refused_for_another_project() {
    let fixture = Fixture::new();
    let all = Limited::new(fixture.real().await.router).await;
    let (app, other) = (all.app.as_str(), all.other.as_str());
    let account = Some(all.account.as_str());
    for (account, limit, only_own, fits) in [
        (None, vec![], false, true),
        (None, vec![], true, false),
        (account, vec![], false, true),
        (account, vec![], true, false),
        (account, vec![app], false, true),
        (account, vec![app], true, true),
        (account, vec![other], false, false),
        (account, vec![other], true, false),
        (account, vec![other, app], true, true),
    ] {
        let case = format!("{account:?} {limit:?} {only_own}");
        assert_eq!(all.name(false, only_own).await.0, StatusCode::OK, "{case}");
        assert_eq!(all.limit(&limit).await.0, StatusCode::OK, "{case}");
        assert_eq!(all.sign_in(account).await.0, StatusCode::OK, "{case}");
        let (status, answer) = all.name(true, only_own).await;
        if fits {
            assert_eq!(status, StatusCode::OK, "{case}: {answer}");
        } else {
            let found = &answer["error"]["details"]["problems"];
            let problem = json!(["condition@/settings/defaultProfileId"]);
            assert_eq!(*found, problem, "{case}");
        }
    }
}

/// What a project was given stays right when the account or the profile changes.
#[tokio::test]
async fn an_account_stays_for_the_projects_that_use_it() {
    let fixture = Fixture::new();
    let all = Limited::new(fixture.real().await.router).await;
    let (app, other) = (all.app.as_str(), all.other.as_str());
    assert_eq!(all.sign_in(Some(&all.account)).await.0, StatusCode::OK);
    assert_eq!(all.limit(&[app]).await.0, StatusCode::OK);
    assert_eq!(all.name(true, true).await.0, StatusCode::OK);
    for limit in [vec![other], vec![]] {
        let (status, answer) = all.limit(&limit).await;
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        assert!(answer.to_string().contains("a project"), "{answer}");
    }
    let (_, answer) = all.sign_in(None).await;
    let problem = json!(["condition@/accountId"]);
    assert_eq!(answer["error"]["details"]["problems"], problem);
    assert_eq!(all.limit(&[app, other]).await.0, StatusCode::OK);

    // Without the project that names it, all is allowed again.
    assert_eq!(all.name(false, true).await.0, StatusCode::OK);
    assert_eq!(all.limit(&[other]).await.0, StatusCode::OK);
    assert_eq!(all.sign_in(None).await.0, StatusCode::OK);
}

/// A workflow whose draft names `profile` as the reviewer: a copy of Review.
async fn drafted(router: &Router, name: &str, profile: &str) -> (String, Value) {
    let new = json!({
        "idempotencyKey": name, "name": name, "copyFrom": format!("{:028x}", 4)
    });
    let made = done(router, "createWorkflow", post(WORKFLOWS, &new)).await;
    let path = format!("{WORKFLOWS}/{}", id_of(&made));
    let version = read(&format!("{path}/versions/1"));
    let mut graph = done(router, "getWorkflowVersion", version).await["graph"].take();
    let nodes = graph["nodes"].as_array_mut().unwrap();
    nodes.iter_mut().find(|n| n["action"] == "review").unwrap()["profileId"] = json!(profile);
    let draft = put(
        &format!("{path}/draft"),
        &json!({ "expectedRevision": 1, "graph": graph }),
    );
    let saved = done(router, "saveWorkflowDraft", draft).await;
    (path, saved)
}

async fn is_valid(router: &Router, graph: &Value) -> bool {
    let check = post("/v1/workflow-graphs/validate", &json!({ "graph": graph }));
    done(router, "validateWorkflowGraph", check).await["valid"] == true
}

#[tokio::test]
async fn a_version_that_names_no_profile_that_is_there_is_not_published() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let (path, saved) = drafted(&router, "Mine", "0f").await;
    assert_eq!(saved["issues"].as_array().unwrap().len(), 1, "{saved}");
    assert!(!is_valid(&router, &saved["graph"]).await);
    let list = read(&format!("{path}/versions"));
    let list = done(&router, "listWorkflowVersions", list).await;
    assert_eq!(list["items"][0]["issues"], saved["issues"]);
    let publish = post(
        &format!("{path}/versions/1/publish"),
        &json!({ "idempotencyKey": "k" }),
    );
    conflict(&router, "publishWorkflowVersion", publish).await;
}

#[tokio::test]
async fn a_profile_that_a_published_version_names_stays() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let id = add_profile(&router, "one").await;
    let profile = format!("{PROFILES}/{id}");
    let (path, saved) = drafted(&router, "Mine", &id).await;
    assert_eq!(saved["issues"], json!([]));
    assert!(is_valid(&router, &saved["graph"]).await);

    // A draft keeps nothing: it says that the profile is gone.
    done(&router, "deleteProfile", delete_at(&profile, 1)).await;
    let first = format!("{path}/versions/1");
    let now = done(&router, "getWorkflowVersion", read(&first)).await;
    assert_eq!(now["issues"].as_array().unwrap().len(), 1, "{now}");

    let id = add_profile(&router, "two").await;
    let profile = format!("{PROFILES}/{id}");
    let (path, _) = drafted(&router, "Other", &id).await;
    let publish = json!({ "idempotencyKey": "k" });
    let publish = post(&format!("{path}/versions/1/publish"), &publish);
    let published = done(&router, "publishWorkflowVersion", publish).await;
    assert_eq!(published["state"], "published");
    let why = conflict(&router, "deleteProfile", delete_at(&profile, 1)).await;
    assert!(why.contains("a published version"), "{why}");
    let revision = done(&router, "getWorkflow", read(&path)).await["revision"].clone();
    let delete = delete_at(&path, revision.as_i64().unwrap());
    done(&router, "deleteWorkflow", delete).await;
    done(&router, "deleteProfile", delete_at(&profile, 1)).await;
}
