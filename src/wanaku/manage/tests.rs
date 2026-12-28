use super::*;
use crate::{
    db::Store,
    mcp::{McpServerSpec, McpTransport},
    settings::WanakuSettings,
};

const DOCS: &str = "https://docs.example.test/mcp";

struct World {
    _dir: tempfile::TempDir,
    hub: simhub::Simhub,
    store: Store,
    settings: WanakuSettings,
}

/// Two tools, a resource and a prompt.
fn offer(hub: &simhub::Simhub) {
    let schema = json!({ "type": "object", "properties": { "q": { "type": "string" } } });
    let search = json!({ "name": "search", "description": "Searches.", "inputSchema": schema });
    let manual =
        json!({ "name": "User manual", "location": "docs://manual", "mimeType": "text/markdown" });
    let arguments = json!([{ "name": "topic", "required": true }]);
    let explain = json!({ "name": "explain", "arguments": arguments });
    hub.offer(DOCS, "tools", search);
    hub.offer(DOCS, "tools", json!({ "name": "delete:all/now" }));
    hub.offer(DOCS, "resources", manual);
    hub.offer(DOCS, "prompts", explain);
}

/// A Wanaku with Amaru's own forward `docs`, which offers one of each kind.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let hub = simhub::Simhub::start(dir.path()).await.unwrap();
    offer(&hub);
    let store = Store::open(&dir.path().join("db.sqlite")).unwrap();
    let docs = McpServerSpec {
        name: "Docs".into(),
        transport: McpTransport::Http,
        url: DOCS.into(),
        ..McpServerSpec::default()
    };
    store.create_mcp_server(&docs, None, &[]).unwrap();
    let settings = WanakuSettings {
        enabled: true,
        api_url: hub.wanaku_url(),
        ..WanakuSettings::default()
    };
    crate::wanaku::sync(&settings, &store, "docs")
        .await
        .unwrap();
    World {
        _dir: dir,
        hub,
        store,
        settings,
    }
}

impl World {
    fn client(&self) -> Client<'_> {
        Client::new(&self.settings)
    }

    async fn enabled(&self, tool: &str) -> bool {
        let all = self.client().inventory().await.unwrap().tools;
        all.iter().find(|t| t.name == tool).unwrap().enabled
    }
}

fn forward(name: &str, address: &str) -> ForwardSpec {
    ForwardSpec {
        name: name.into(),
        address: address.into(),
        namespace: "amaru".into(),
    }
}

fn status(error: &anyhow::Error) -> u16 {
    error.downcast_ref::<Refused>().unwrap().status
}

#[tokio::test]
async fn the_inventory_says_what_each_forward_offers() {
    let w = world().await;
    let all = w.client().inventory().await.unwrap();
    assert_eq!(all.namespaces, ["amaru", "default", "staging"]);
    let names: Vec<&str> = all.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["delete:all/now", "search"]);
    let search = &all.tools[1];
    assert_eq!(search.forward.as_deref(), Some("docs"));
    assert_eq!(search.namespace, "amaru");
    assert!(search.enabled && search.input_schema.is_some());
    assert_eq!(all.resources[0].uri.as_deref(), Some("docs://manual"));
    assert_eq!(all.resources[0].mime_type.as_deref(), Some("text/markdown"));
    assert!(all.prompts[0].arguments[0].required);
    assert!(all.forwards[0].managed);
    assert_eq!(all.forwards[0].address, DOCS);
    w.hub.check_no_unknown().unwrap();
}

#[tokio::test]
async fn a_tool_is_turned_off_and_on_by_the_name_wanaku_compares() {
    let w = world().await;
    let client = w.client();
    // Encoding its ':' or '/' would name another tool to Wanaku.
    let off = client
        .set_enabled(Kind::Tools, "amaru", "delete:all/now", false)
        .await
        .unwrap();
    assert!(!off.enabled);
    assert!(!w.enabled("delete:all/now").await && w.enabled("search").await);
    client
        .set_enabled(Kind::Tools, "amaru", "delete:all/now", true)
        .await
        .unwrap();
    assert!(w.enabled("delete:all/now").await);
    let gone = client
        .set_enabled(Kind::Tools, "amaru", "nope", false)
        .await;
    assert_eq!(status(&gone.unwrap_err()), 404);
}

#[tokio::test]
async fn a_name_wanaku_cannot_find_says_so() {
    let w = world().await;
    for name in ["User manual", "../forwards/docs", ""] {
        let answer = w
            .client()
            .set_enabled(Kind::Resources, "amaru", name, false)
            .await;
        let error = answer.unwrap_err();
        assert_eq!(status(&error), 422, "{name}");
        assert!(error.to_string().contains("cannot find"), "{error}");
    }
}

#[tokio::test]
async fn what_is_turned_off_stays_off_while_its_server_is_down() {
    let w = world().await;
    let client = w.client();
    client
        .set_enabled(Kind::Tools, "amaru", "search", false)
        .await
        .unwrap();
    // The daemon starts while the server is down, and again when it is up.
    w.hub.set_down(DOCS, true);
    let failures = crate::wanaku::reconcile(&w.settings, &w.store).await;
    assert!(failures.unwrap().is_empty());
    let down = &client.inventory().await.unwrap().forwards[0];
    assert!(!down.available && down.status.is_some());
    w.hub.set_down(DOCS, false);
    crate::wanaku::reconcile(&w.settings, &w.store)
        .await
        .unwrap();
    assert!(client.inventory().await.unwrap().forwards[0].available);
    assert!(!w.enabled("search").await);
}

#[tokio::test]
async fn a_hand_made_forward_is_added_changed_refreshed_and_removed() {
    let w = world().await;
    let client = w.client();
    let down = forward("mine", "http://unreachable.test/mcp");
    let added = client.add_forward(&down).await.unwrap();
    assert!(!added.available && !added.managed, "added all the same");
    let again = client.add_forward(&down).await.unwrap_err();
    assert_eq!(status(&again), 409);

    let mut labelled = w.hub.forwards()["mine"].clone();
    labelled["labels"] = json!({ "team": "a" });
    w.hub.add_forward(labelled);
    let moved = forward("mine", "http://mine.test/mcp");
    assert!(client.change_forward(&moved).await.unwrap().available);
    assert_eq!(w.hub.forwards()["mine"]["labels"]["team"], "a");
    // A new address that does not answer changes nothing.
    let broken = client.change_forward(&down).await.unwrap_err();
    assert_eq!(status(&broken), 502);
    assert_eq!(w.hub.forwards()["mine"]["address"], "http://mine.test/mcp");

    w.hub.set_down("http://mine.test/mcp", true);
    assert!(!client.refresh("mine").await.unwrap().available);
    client.remove_forward("mine").await.unwrap();
    assert!(!w.hub.forwards().contains_key("mine"));
    let gone = client.remove_forward("mine").await.unwrap_err();
    assert_eq!(status(&gone), 404);
    w.hub.check_no_unknown().unwrap();
}

#[tokio::test]
async fn a_forward_made_outside_amaru_is_found_by_the_name_wanaku_compares() {
    let w = world().await;
    let client = w.client();
    let there = json!({ "name": "team:docs", "address": DOCS, "namespace": "amaru" });
    w.hub.add_forward(there);
    assert!(client.refresh("team:docs").await.unwrap().available);
    let moved = forward("team:docs", "http://moved.test/mcp").clean();
    client.change_forward(&moved.unwrap()).await.unwrap();
    client.remove_forward("team:docs").await.unwrap();
    assert!(!w.hub.forwards().contains_key("team:docs"));

    for name in ["team docs", "team/docs", ".."] {
        for refused in [
            client.refresh(name).await.map(drop),
            client.remove_forward(name).await,
        ] {
            let error = refused.unwrap_err();
            assert_eq!(status(&error), 422, "{name}");
            assert!(error.to_string().contains("cannot find"), "{error}");
        }
    }
    w.hub.check_no_unknown().unwrap();
}

#[tokio::test]
async fn the_forward_of_an_mcp_server_is_only_refreshed() {
    let w = world().await;
    let client = w.client();
    let moved = forward("docs", "http://elsewhere.test/mcp");
    assert_eq!(
        status(&client.change_forward(&moved).await.unwrap_err()),
        409
    );
    assert_eq!(
        status(&client.remove_forward("docs").await.unwrap_err()),
        409
    );
    assert_eq!(w.hub.forwards()["docs"]["address"], DOCS);
    assert!(client.refresh("docs").await.unwrap().available);
}

#[test]
fn a_forwards_name_is_one_wanaku_can_find_and_its_address_holds_no_secret() {
    let clean = forward(" mine ", " http://a.test/mcp ").clean().unwrap();
    clean.check_name().unwrap();
    assert_eq!(
        (clean.name.as_str(), clean.address.as_str()),
        ("mine", "http://a.test/mcp")
    );
    for name in ["", "a b", "a/b", ".."] {
        assert!(
            forward(name, "http://a.test").check_name().is_err(),
            "{name}"
        );
    }
    let secret = forward("a", "http://a.test/${TOKEN}").clean().unwrap_err();
    assert!(secret.to_string().contains("MCP server"));
}
