//! Projects, the policy, and what their settings mean.

use super::{named_profiles::add_profile, *};
use crate::api::settings::{POLICY, PROJECT};

const PROJECTS: &str = "/v1/projects";

fn new(key: &str, repository: &str, settings: &Value) -> Request {
    let body = json!({ "idempotencyKey": key, "repository": repository, "settings": settings });
    request(&Method::POST, PROJECTS, &body.to_string())
}

fn change(id: &str, revision: u32, settings: &Value) -> Request {
    let body = json!({ "expectedRevision": revision, "settings": settings });
    request(&Method::PUT, &format!("{PROJECTS}/{id}"), &body.to_string())
}

fn policy(revision: u32, policy: &Value) -> Request {
    let body = json!({ "expectedRevision": revision, "policy": policy });
    request(&Method::PUT, "/v1/policy", &body.to_string())
}

#[tokio::test]
async fn a_project_keeps_what_the_operator_gave() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let given = json!({ "intake": { "labels": ["amaru"] } });
    let create = async |key, repository| {
        let made = new(key, repository, &given);
        ask(&router, "createProject", made).await
    };
    let (status, _, project) = create("k", "acme/app").await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(project["settings"], given);
    assert_eq!(project["revision"], 1);
    assert_eq!(create("k", "acme/app").await.2, project);
    assert_eq!(code(&create("l", "Acme/App").await.2), "conflict");
}

#[tokio::test]
async fn a_project_changes_at_the_revision_that_was_read() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let made = send(&router, new("k", "acme/app", &json!({}))).await.1;
    let id = made["id"].as_str().unwrap();
    let path = format!("{PROJECTS}/{id}");
    let settings = json!({ "plan": "on" });
    let update = async || ask(&router, "updateProject", change(id, 1, &settings)).await;
    let changed = update().await.2;
    assert_eq!(changed["settings"], settings);
    let late = update().await;
    assert_eq!(late.0, StatusCode::CONFLICT);
    assert_eq!(late.2["error"]["details"]["currentRevision"], 2);

    let get = async || ask(&router, "getProject", request(&Method::GET, &path, "")).await;
    assert_eq!(get().await.2, changed);
    let delete = async |revision| {
        let path = format!("{path}?expectedRevision={revision}");
        let delete = request(&Method::DELETE, &path, "");
        ask(&router, "deleteProject", delete).await.0
    };
    assert_eq!(delete(1).await, StatusCode::CONFLICT);
    assert_eq!(delete(2).await, StatusCode::NO_CONTENT);
    assert_eq!(get().await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn projects_are_listed_in_pages() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    for name in ["a", "b", "c"] {
        let made = new(name, &format!("acme/{name}"), &json!({}));
        assert_eq!(send(&router, made).await.0, StatusCode::CREATED);
        // The ids of one millisecond have no order.
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let (mut names, mut cursor) = (Vec::new(), String::new());
    loop {
        let path = format!("{PROJECTS}?limit=2{cursor}");
        let page = ask(&router, "listProjects", request(&Method::GET, &path, ""))
            .await
            .2;
        let items = page["items"].as_array().unwrap();
        names.extend(items.iter().map(|p| p["repository"].clone()));
        let Some(next) = page["nextCursor"].as_str() else {
            break;
        };
        cursor = format!("&cursor={next}");
    }
    assert_eq!(names, ["acme/a", "acme/b", "acme/c"]);
}

/// For a project of `acme/app`.
#[tokio::test]
async fn settings_that_contradict_each_other_are_refused() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let made = new("k", "acme/app", &json!({}));
    let made = send(&router, made).await.1;
    let id = made["id"].as_str().unwrap();
    let refused: Value = serde_json::from_str(include_str!("refused-settings.json")).unwrap();
    for refused in refused.as_array().unwrap() {
        let problem = refused["problem"].as_str().unwrap();
        let settings = &refused["settings"];
        is_invalid(&router, new("l", "acme/app", settings), problem).await;
        is_invalid(&router, change(id, 1, settings), problem).await;
    }
}

#[tokio::test]
async fn settings_that_agree_are_taken() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let made = new("k", "acme/app", &json!({}));
    let made = send(&router, made).await.1;
    let id = made["id"].as_str().unwrap();
    let (a, b) = (
        add_profile(&router, "a").await,
        add_profile(&router, "b").await,
    );
    let fine = json!({
        "tracker": { "kind": "github", "repository": "acme/issues", "work": "tests" },
        "fork": "bot/app",
        "plan": "adaptive",
        "review": { "selfReview": "other_agent", "reviewerProfileId": a },
        "effort": { "max": "balanced", "triageProfileId": b },
        "pullRequestReview": {
            "reviewerProfileIds": [a, b],
            "footers": { "approve": "Your turn, @{{author}}." }
        },
        "attribution": {
            "author": { "login": "renovate[bot]" },
            "coAuthors": [{ "login": "ann" }, { "name": "Ann", "email": "ann@example.org" }]
        }
    });
    assert_eq!(send(&router, change(id, 1, &fine)).await.0, StatusCode::OK);
}

async fn get_policy(router: &Router) -> Value {
    let get = request(&Method::GET, "/v1/policy", "");
    ask(router, "getPolicy", get).await.2
}

#[tokio::test]
async fn the_policy_starts_with_the_defaults() {
    let fixture = Fixture::new();
    let policy = get_policy(&fixture.real().await.router).await;
    let guard = json!({
        "enabled": true, "inputs": ["issue", "review"], "onError": "block", "timeout": "15m"
    });
    let defaults = json!({ "pollInterval": "1m", "maxParallel": 2, "guard": guard });
    assert_eq!(policy["effective"], defaults);
    assert_eq!(policy["revision"], 1);
}

#[tokio::test]
async fn a_change_of_the_policy_keeps_the_other_defaults() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let given = json!({ "maxParallel": 4, "guard": { "onError": "allow" } });
    let set = ask(&router, "updatePolicy", policy(1, &given)).await.2;
    assert_eq!(set["revision"], 2);
    let effective = &set["effective"];
    assert_eq!(effective["maxParallel"], 4);
    assert_eq!(effective["guard"]["onError"], "allow");
    assert_eq!(effective["guard"]["inputs"], json!(["issue", "review"]));
    assert_eq!(get_policy(&router).await, set);
    let late = ask(&router, "updatePolicy", policy(1, &given)).await;
    assert_eq!(late.2["error"]["details"]["currentRevision"], 2);
}

#[tokio::test]
async fn a_bot_login_with_a_space_is_refused() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let spaced = policy(1, &json!({ "botLogin": "amaru bot" }));
    is_invalid(&router, spaced, "pattern@/policy/botLogin").await;
    let login = policy(1, &json!({ "botLogin": "amaru-bot" }));
    assert_eq!(send(&router, login).await.0, StatusCode::OK);
}

/// Taken as it is, it would turn the guard off for what it means.
#[tokio::test]
async fn an_input_that_the_guard_does_not_know_is_refused() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let typo = policy(1, &json!({ "guard": { "inputs": ["issue", "reviews"] } }));
    is_invalid(&router, typo, "enum@/policy/guard/inputs").await;
    let all = policy(
        1,
        &json!({ "guard": { "inputs": ["issue", "review", "checks"] } }),
    );
    assert_eq!(send(&router, all).await.0, StatusCode::OK);
}

fn digest(settings: &Value) -> String {
    let resolved = Resolved::new(&SCHEMAS, PROJECT, settings).unwrap();
    resolved.digest().unwrap()
}

/// The digest of these settings on any machine: a program in another language
/// computed it too. It changes when a default does, as the same settings then
/// mean something else.
#[test]
fn the_digest_of_the_defaults_is_known() {
    assert_eq!(
        digest(&json!({})),
        "c214e4903423b5162ff6aab050ce0b002441baf87c20e3144fd4139bd3c4829c"
    );
}

/// Take fields with their default out, any of them: it means the same.
#[test]
fn a_default_that_is_given_does_not_change_the_digest() {
    let own =
        json!({ "fork": "bot/app", "checks": [{ "name": "a", "run": "b", "timeout": "1m" }] });
    let whole = Resolved::new(&SCHEMAS, PROJECT, &own).unwrap().values;
    let expected = digest(&own);
    let fields: Vec<&String> = whole.as_object().unwrap().keys().collect();
    assert!(fields.len() < 32, "more than the bits of a number");
    // Which fields to leave out, from a generator with a fixed start.
    let mut bits: u32 = 1;
    for _ in 0..300 {
        bits = bits.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut some = whole.clone();
        for (i, field) in fields.iter().enumerate() {
            if own.get(field).is_none() && bits >> i & 1 == 1 {
                some.as_object_mut().unwrap().remove(*field);
            }
        }
        assert_eq!(digest(&some), expected, "{some}");
        some["maxFixRounds"] = json!(4);
        assert_ne!(digest(&some), expected);
    }
}

/// The settings in an example of Amaru Light, also those in a comment.
fn example(name: &str) -> Value {
    let path = format!("{}/../examples/{name}.yaml", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let lines = text.lines().map(|line| {
        let Some((before, comment)) = line.split_once('#').filter(|(b, _)| b.trim().is_empty())
        else {
            return line.to_owned();
        };
        let comment = comment.strip_prefix(' ').unwrap_or(comment);
        let word = comment
            .trim_start()
            .split([' ', ':'])
            .next()
            .unwrap_or_default();
        let key = comment.trim_start()[word.len()..].starts_with(':');
        let key = key && word.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        if word == "-" || key {
            format!("{before}{comment}")
        } else {
            String::new()
        }
    });
    serde_yaml::from_str(&lines.collect::<Vec<_>>().join("\n")).unwrap()
}

/// The paths to every value. The items of a list have no step of their own.
fn paths(value: &Value, at: &str, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                let name = if at.is_empty() {
                    name.clone()
                } else {
                    format!("{at}.{name}")
                };
                paths(value, &name, found);
            }
        }
        Value::Array(items) if items.iter().any(Value::is_object) => {
            items.iter().for_each(|item| paths(item, at, found));
        }
        _ => {
            found.insert(at.to_owned());
        }
    }
}

/// Settings that use every field of the contract, once for each tracker.
fn everything() -> [Value; 2] {
    let person = json!({ "name": "Ann", "email": "ann@example.org" });
    let settings = json!({
        "tracker": { "kind": "github", "repository": "a/b", "work": "tests" },
        "fork": "bot/app",
        "intake": { "assignee": "bot", "analyzeLabel": "analyze" },
        "defaultProfileId": "p",
        "checks": [{ "name": "a", "run": "b", "timeout": "1m" }],
        "review": { "reviewerProfileId": "p" },
        "effort": {
            "triageProfileId": "p",
            "profiles": [{ "phase": "plan", "level": "max", "profileId": "p" }]
        },
        "attribution": { "author": { "login": "a" }, "coAuthors": [person] }
    });
    let mut jira = settings.clone();
    jira["tracker"] = json!({
        "kind": "jira", "url": "https://jira.example.org", "projectKey": "A",
        "credentialRef": "J", "user": "u", "query": "q"
    });
    [settings, jira]
}

/// The rows of `light-keys.txt`: a key of Amaru Light, and its place.
fn rows() -> Vec<(&'static str, &'static str)> {
    let lines = include_str!("light-keys.txt").lines();
    let rows = lines.filter(|line| !line.starts_with('#') && !line.is_empty());
    let rows = rows.map(|line| line.split_once(' ').unwrap());
    rows.map(|(key, place)| (key, place.trim())).collect()
}

/// Whether `row` is `path`, or has it inside.
fn covers(row: &str, path: &str) -> bool {
    let rest = path.strip_prefix(row);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

#[test]
fn each_setting_of_amaru_light_has_a_place() {
    let mut keys = BTreeSet::new();
    for name in ["project", "daemon", "amaru"] {
        paths(&example(name), "", &mut keys);
    }
    assert!(keys.len() > 80, "{keys:?}");
    // Words of a comment that look like a setting.
    for word in ["before", "review.adaptive"] {
        assert!(keys.remove(word), "{word}");
    }
    keys.retain(|key| !rows().iter().any(|(row, _)| covers(row, key)));
    assert!(keys.is_empty(), "no row in light-keys.txt: {keys:?}");
}

/// Each place is in the contract, and no field of the contract is without a
/// row, unless Amaru Light has no such thing.
#[test]
fn the_places_are_those_of_the_contract() {
    let mut fields = BTreeSet::new();
    for settings in everything() {
        let whole = Resolved::new(&SCHEMAS, PROJECT, &settings).unwrap().values;
        let problems = SCHEMAS.check(PROJECT, &whole).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        paths(&json!({ "project": whole }), "", &mut fields);
    }
    let policy = json!({ "expectedRevision": 1, "policy": { "botLogin": "bot" } });
    let mut policy = Resolved::new(&SCHEMAS, POLICY, &policy).unwrap().values;
    assert!(SCHEMAS.check(POLICY, &policy).unwrap().is_empty());
    policy.as_object_mut().unwrap().remove("expectedRevision");
    paths(&policy, "", &mut fields);

    let mut left = fields.clone();
    // `jira` or its absence says it.
    left.remove("project.tracker.kind");
    for (key, place) in rows() {
        let (kind, place) = place.split_once(": ").unwrap();
        if matches!(kind, "other" | "dropped") {
            continue;
        }
        let place = format!("{kind}.{place}");
        assert!(
            fields.iter().any(|field| covers(&place, field)),
            "{key}: {place}"
        );
        left.retain(|field| !covers(&place, field));
    }
    assert!(left.is_empty(), "no row has {left:?}");
}
