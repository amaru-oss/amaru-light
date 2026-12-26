use crate::{
    agents::{InUse, ProfileSpec},
    db::Store,
    mcp::{McpServerSpec, McpTest, ProfileMcpServer},
};

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db.sqlite")).unwrap();
    store.add_claude();
    (dir, store)
}

fn spec(name: &str) -> McpServerSpec {
    McpServerSpec {
        name: name.into(),
        command: "npx".into(),
        args: vec!["-y".into(), "@playwright/mcp".into()],
        ..McpServerSpec::default()
    }
}

fn is_in_use(e: &anyhow::Error) -> bool {
    e.downcast_ref::<InUse>().is_some()
}

#[test]
fn servers_are_created_with_their_roles_in_one_go() {
    let (_dir, store) = store();
    let s = store
        .create_mcp_server(
            &spec("Playwright"),
            Some("playwright"),
            &["qa-engineer".into()],
        )
        .unwrap();
    assert_eq!(s.id, "playwright");
    assert_eq!(s.catalog.as_deref(), Some("playwright"));
    assert_eq!(store.mcp_server_roles(&s.id).unwrap(), ["qa-engineer"]);
    let role = store.role("qa-engineer").unwrap().unwrap();
    assert_eq!(role.mcp_servers, ["playwright"]);
    let again = store
        .create_mcp_server(&spec("Playwright"), None, &[])
        .unwrap();
    assert_eq!(again.id, "playwright-2");
}

#[test]
fn an_unknown_role_saves_nothing() {
    let (_dir, store) = store();
    assert!(
        store
            .create_mcp_server(&spec("Fetch"), None, &["nope".into()])
            .is_err()
    );
    assert!(store.mcp_servers().unwrap().is_empty());
}

#[test]
fn updates_and_tests_are_kept() {
    let (_dir, store) = store();
    let s = store.create_mcp_server(&spec("Fetch"), None, &[]).unwrap();
    let mut changed = s.spec.clone();
    changed.enabled = false;
    let s = store.update_mcp_server(&s.id, &changed).unwrap();
    assert!(!s.spec.enabled);
    let test = McpTest {
        ok: true,
        at: "2026-12-14T10:00:00Z".into(),
        millis: 120,
        tools: vec!["fetch".into()],
        error: None,
    };
    store.record_mcp_test(&s.id, &test).unwrap();
    assert_eq!(
        store.mcp_server(&s.id).unwrap().unwrap().last_test,
        Some(test)
    );
    assert!(store.update_mcp_server("nope", &changed).is_err());
}

#[test]
fn links_go_both_ways() {
    let (_dir, store) = store();
    let s = store.create_mcp_server(&spec("Fetch"), None, &[]).unwrap();
    store
        .set_mcp_server_roles(&s.id, &["code-reviewer".into(), "qa-engineer".into()])
        .unwrap();
    let role = store.set_role_mcp_servers("code-reviewer", &[]).unwrap();
    assert!(role.mcp_servers.is_empty());
    assert_eq!(store.mcp_server_roles(&s.id).unwrap(), ["qa-engineer"]);
    assert!(
        store
            .set_role_mcp_servers("qa-engineer", &["nope".into()])
            .is_err()
    );
    assert_eq!(store.mcp_server_roles(&s.id).unwrap(), ["qa-engineer"]);
}

#[test]
fn a_server_in_use_is_not_deleted() {
    let (_dir, store) = store();
    let s = store.create_mcp_server(&spec("Fetch"), None, &[]).unwrap();
    let profile = store
        .create_profile(&ProfileSpec {
            name: "QA".into(),
            role: "qa-engineer".into(),
            runtime: "claude".into(),
            mcp_servers: vec![ProfileMcpServer {
                server: s.id.clone(),
                project: Some("me/app".into()),
                active: true,
            }],
            ..ProfileSpec::default()
        })
        .unwrap();
    assert_eq!(profile.mcp_servers[0].project.as_deref(), Some("me/app"));
    let err = store.delete_mcp_server(&s.id).unwrap_err();
    assert!(is_in_use(&err));
    assert!(format!("{err:#}").contains("profile QA"));
    store.delete_profile(&profile.id).unwrap();
    store.delete_mcp_server(&s.id).unwrap();
    assert!(store.mcp_server(&s.id).unwrap().is_none());
}

#[test]
fn deleting_a_role_drops_its_links() {
    let (_dir, store) = store();
    let role = store
        .create_role(&crate::agents::RoleSpec {
            name: "Researcher".into(),
            ..Default::default()
        })
        .unwrap();
    let s = store
        .create_mcp_server(&spec("Fetch"), None, std::slice::from_ref(&role.id))
        .unwrap();
    store.delete_role(&role.id).unwrap();
    assert!(store.mcp_server_users(&s.id).unwrap().is_empty());
    store.delete_mcp_server(&s.id).unwrap();
}
