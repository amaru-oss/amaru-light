//! Secrets go in, and only their names come out.

use super::*;
use std::path::Path as FilePath;

const VALUE: &str = "ghp_a-value-that-is-easy-to-find";

fn set(name: &str, value: &str) -> Request {
    let body = json!({ "value": value }).to_string();
    request(&Method::PUT, &format!("/v1/secrets/{name}"), &body)
}

fn delete(name: &str) -> Request {
    request(&Method::DELETE, &format!("/v1/secrets/{name}"), "")
}

/// The files in `folder` that have `value` in them.
fn having(folder: &FilePath, value: &str) -> Vec<String> {
    let files = folder.read_dir().unwrap().map(|e| e.unwrap().path());
    let found = files.filter(|file| {
        let bytes = std::fs::read(file).unwrap();
        bytes.windows(value.len()).any(|w| w == value.as_bytes())
    });
    found.map(|f| f.display().to_string()).collect()
}

#[tokio::test]
async fn a_secret_is_set_listed_and_deleted() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let (status, _, first) = ask(&router, "setSecret", set("GH_TOKEN", "old")).await;
    assert_eq!(
        (status, &first["name"]),
        (StatusCode::OK, &json!("GH_TOKEN"))
    );
    let (_, _, second) = ask(&router, "setSecret", set("GH_TOKEN", "new")).await;
    ask(&router, "setSecret", set("A", "a")).await;

    let list = || request(&Method::GET, "/v1/secrets", "");
    let (_, _, all) = ask(&router, "listSecrets", list()).await;
    assert_eq!(all["items"][0]["name"], "A");
    // What was answered is what is stored.
    assert_eq!(all["items"][1], second);
    let gone = ask(&router, "deleteSecret", delete("GH_TOKEN")).await;
    assert_eq!(gone.0, StatusCode::NO_CONTENT);
    let again = ask(&router, "deleteSecret", delete("GH_TOKEN")).await;
    assert_eq!(again.0, StatusCode::NOT_FOUND);
    let (_, _, left) = ask(&router, "listSecrets", list()).await;
    assert_eq!(left["items"].as_array().unwrap().len(), 1);
}

/// Neither an answer nor a file has a value that was sent, also not one that
/// was refused. The files are the database, its log and the key.
#[tokio::test]
async fn a_value_is_nowhere() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let long = VALUE.repeat(65_536 / VALUE.len() + 1);
    let mut answers = Vec::new();
    for (name, value) in [("MARKER", VALUE), ("1BAD", VALUE), ("LONG", &long)] {
        answers.push(ask(&started.router, "setSecret", set(name, value)).await);
    }
    let statuses: Vec<u16> = answers.iter().map(|a| a.0.as_u16()).collect();
    assert_eq!(statuses, [200, 400, 400]);
    assert!(!format!("{answers:?}").contains(VALUE));
    assert!(started.reports.lock().unwrap().is_empty());

    let folder = started.folder.path();
    // The search does find what is there, before and after the close.
    assert!(!having(folder, "MARKER").is_empty());
    assert_eq!(having(folder, VALUE), Vec::<String>::new());
    started.database.close().await;
    assert!(!having(folder, "MARKER").is_empty());
    assert_eq!(having(folder, VALUE), Vec::<String>::new());
}

#[tokio::test]
async fn a_secret_that_the_contract_does_not_allow_is_refused() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    let name = "A".repeat(129);
    for name in ["1A", "A-B", "%2E%2E", "%FF", &name] {
        is_invalid(&router, set(name, "a"), "secretName").await;
        is_invalid(&router, delete(name), "secretName").await;
    }
    is_invalid(&router, set("A", ""), "minLength@/value").await;
}
