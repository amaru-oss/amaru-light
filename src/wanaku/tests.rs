use super::*;
use crate::mcp::McpServerSpec;
use serde_json::json;

fn http(name: &str, url: &str, headers: &[(&str, &str)]) -> McpServerSpec {
    McpServerSpec {
        name: name.into(),
        transport: McpTransport::Http,
        url: url.into(),
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        ..McpServerSpec::default()
    }
}

fn stdio(name: &str) -> McpServerSpec {
    McpServerSpec {
        name: name.into(),
        command: "uvx".into(),
        args: vec!["mcp-server-fetch".into()],
        ..McpServerSpec::default()
    }
}

#[test]
fn a_forward_is_labelled_as_amarus_and_passes_on_its_headers() {
    let spec = http(
        "GitHub",
        "https://api.example.test/mcp",
        &[("Authorization", "Bearer ${GH_TOKEN}"), ("X-Team", "a")],
    );
    let body = forward_body("github", &spec, "amaru");
    assert_eq!(
        body,
        json!({
            "name": "github",
            "address": "https://api.example.test/mcp",
            "namespace": "amaru",
            "labels": {
                "managed-by": "amaru",
                "wanaku.forward_headers": "Authorization,X-Team",
            },
        })
    );
    // No header, no pass-through label, and no secret in the body.
    let plain = forward_body("docs", &http("Docs", "https://d.test/mcp", &[]), "amaru");
    assert_eq!(plain["labels"], json!({ "managed-by": "amaru" }));
}

#[test]
fn stdio_servers_and_secret_urls_cannot_be_forwards() {
    assert!(unsupported(&stdio("Fetch")).unwrap().contains("stdio"));
    let secret = http("S", "https://x.test/${TOKEN}/mcp", &[]);
    assert!(unsupported(&secret).unwrap().contains("URL"));
    assert_eq!(unsupported(&http("H", "https://x.test/mcp", &[])), None);
}

#[test]
fn a_reply_is_its_body_then_its_status() {
    let (status, body) = parse_reply("{\"data\":[],\"error\":null}\n200\n").unwrap();
    assert_eq!(status, 200);
    assert_eq!(body["data"], json!([]));
    let (status, body) = parse_reply("\n404").unwrap();
    assert_eq!((status, body), (404, Value::Null));
    assert!(parse_reply("connection refused").is_err());
}

#[test]
fn the_curl_config_quotes_the_body() {
    let config = curl_config(
        "http://127.0.0.1:8080/api/v1/forwards",
        "POST",
        Some(&json!({ "name": "a\"b" })),
    );
    assert!(config.contains("request = \"POST\""));
    assert!(
        config.contains(r#"data-binary = "{\"name\":\"a\\\"b\"}""#),
        "{config}"
    );
    assert!(config.contains("write-out = \"\\n%{http_code}\""));
    assert!(config.contains("connect-timeout = 3"), "{config}");
}

#[test]
fn names_are_encoded_for_the_path() {
    assert_eq!(encode("managed-by"), "managed-by");
    assert_eq!(encode("a b/c"), "a%20b%2Fc");
}

struct World {
    _dir: tempfile::TempDir,
    hub: simhub::Simhub,
    store: Store,
    settings: WanakuSettings,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let hub = simhub::Simhub::start(dir.path()).await.unwrap();
    let store = Store::open(&dir.path().join("db.sqlite")).unwrap();
    let settings = WanakuSettings {
        enabled: true,
        api_url: hub.wanaku_url(),
        ..WanakuSettings::default()
    };
    World {
        _dir: dir,
        hub,
        store,
        settings,
    }
}

#[tokio::test]
async fn a_servers_forward_follows_the_store() {
    let w = world().await;
    let server = w
        .store
        .create_mcp_server(&http("Docs", "https://docs.test/mcp", &[]), None, &[])
        .unwrap();
    sync(&w.settings, &w.store, &server.id).await.unwrap();
    let forwards = w.hub.forwards();
    assert_eq!(forwards["docs"]["namespace"], "amaru");
    assert_eq!(forwards["docs"]["labels"]["managed-by"], "amaru");

    // A new address replaces the forward.
    let moved = http("Docs", "https://docs2.test/mcp", &[]);
    w.store.update_mcp_server(&server.id, &moved).unwrap();
    sync(&w.settings, &w.store, &server.id).await.unwrap();
    assert_eq!(
        w.hub.forwards()["docs"]["address"],
        "https://docs2.test/mcp"
    );

    // Disabled: the forward goes; deleted: nothing left to remove.
    let off = McpServerSpec {
        enabled: false,
        ..moved
    };
    w.store.update_mcp_server(&server.id, &off).unwrap();
    sync(&w.settings, &w.store, &server.id).await.unwrap();
    assert!(!w.hub.forwards().contains_key("docs"));
    w.store.delete_mcp_server(&server.id).unwrap();
    sync(&w.settings, &w.store, &server.id).await.unwrap();
    assert!(w.hub.forwards().is_empty());
    w.hub.check_no_unknown().unwrap();
}

#[tokio::test]
async fn an_operators_forward_of_the_same_name_is_neither_replaced_nor_removed() {
    let w = world().await;
    w.hub.add_forward(json!({
        "name": "docs", "address": "https://mine.test/mcp", "namespace": "default",
        "labels": {}, "available": true,
    }));
    let again = w
        .store
        .create_mcp_server(&http("Docs", "https://docs.test/mcp", &[]), None, &[])
        .unwrap();
    let err = sync(&w.settings, &w.store, &again.id).await.unwrap_err();
    assert!(format!("{err:#}").contains("did not register"), "{err:#}");
    Client::new(&w.settings).remove("docs").await.unwrap();
    assert_eq!(w.hub.forwards()["docs"]["address"], "https://mine.test/mcp");
    w.hub.check_no_unknown().unwrap();
}

#[tokio::test]
async fn a_server_whose_discovery_fails_still_gets_its_new_address() {
    let w = world().await;
    let server = w
        .store
        .create_mcp_server(&http("Api", "https://api.test/mcp", &[]), None, &[])
        .unwrap();
    sync(&w.settings, &w.store, &server.id).await.unwrap();
    let broken = http("Api", "https://unreachable.test/mcp", &[]);
    w.store.update_mcp_server(&server.id, &broken).unwrap();
    sync(&w.settings, &w.store, &server.id).await.unwrap();
    let forward = &w.hub.forwards()["api"];
    assert_eq!(forward["address"], "https://unreachable.test/mcp");
    assert_eq!(forward["available"], false);
    let statuses = statuses(&w.settings).await.unwrap();
    assert!(!statuses["api"].available);
    assert!(
        statuses["api"]
            .status
            .as_deref()
            .unwrap()
            .contains("discovery failed")
    );
}

#[tokio::test]
async fn reconcile_registers_every_http_server_and_removes_only_amarus_leftovers() {
    let w = world().await;
    let store = &w.store;
    store
        .create_mcp_server(&http("Docs", "https://docs.test/mcp", &[]), None, &[])
        .unwrap();
    store.create_mcp_server(&stdio("Fetch"), None, &[]).unwrap();
    let off = McpServerSpec {
        enabled: false,
        ..http("Off", "https://off.test/mcp", &[])
    };
    store.create_mcp_server(&off, None, &[]).unwrap();
    // Left by an earlier run, and an operator's own.
    w.hub.add_forward(json!({
        "name": "gone", "address": "https://gone.test/mcp", "namespace": "amaru",
        "labels": { "managed-by": "amaru" }, "available": true,
    }));
    w.hub.add_forward(json!({
        "name": "mine", "address": "https://mine.test/mcp", "namespace": "default",
        "labels": {}, "available": true,
    }));
    let failures = reconcile(&w.settings, store).await.unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    let names: Vec<String> = w.hub.forwards().into_keys().collect();
    assert_eq!(names, ["docs", "mine"]);
    w.hub.check_no_unknown().unwrap();
}

#[tokio::test]
async fn a_wanaku_that_does_not_answer_is_an_error() {
    let settings = WanakuSettings {
        enabled: true,
        api_url: "http://127.0.0.1:9".into(),
        ..WanakuSettings::default()
    };
    let err = Client::new(&settings).forwards().await.unwrap_err();
    assert!(
        format!("{err:#}").contains("cannot reach Wanaku"),
        "{err:#}"
    );
}
