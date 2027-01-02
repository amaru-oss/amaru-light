use super::*;
use rusqlite::Connection;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("state/amaru.db")).unwrap();
    (dir, store)
}

fn rule(event: PullEvent, action: RuleAction) -> DispatchRule {
    DispatchRule {
        id: None,
        event,
        label: None,
        authors: Vec::new(),
        include_drafts: false,
        base: None,
        action,
        enabled: true,
    }
}

#[test]
fn saves_and_lists_the_rules_of_a_project_in_order() {
    let (_dir, store) = store();
    let renovate = DispatchRule {
        authors: vec![" renovate-bot ".into(), String::new()],
        base: Some("  ".into()),
        ..rule(PullEvent::Opened, RuleAction::Babysit)
    };
    let adopt = DispatchRule {
        label: Some(" amaru-adopt ".into()),
        include_drafts: true,
        base: Some("main".into()),
        enabled: false,
        ..rule(PullEvent::Labeled, RuleAction::Takeover)
    };
    let saved = store
        .set_dispatch_rules("me/app", &[renovate, adopt])
        .unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].event, PullEvent::Opened);
    assert_eq!(saved[0].authors, ["renovate-bot"]);
    assert_eq!(saved[0].base, None, "blank is no filter");
    assert_eq!(saved[1].label.as_deref(), Some("amaru-adopt"));
    assert!(saved[1].include_drafts && !saved[1].enabled);
    assert!(saved.iter().all(|r| r.id.is_some()));
    assert_eq!(store.dispatch_rules("ME/APP").unwrap(), saved, "any case");
    assert!(store.dispatch_rules("me/other").unwrap().is_empty());
}

/// The tickets a rule made name its id: saving the list again, reordered or
/// with a rule more, keeps it.
#[test]
fn a_saved_rule_keeps_its_id() {
    let (_dir, store) = store();
    let first = rule(PullEvent::Opened, RuleAction::Babysit);
    let saved = store.set_dispatch_rules("me/app", &[first]).unwrap();
    let id = saved[0].id;
    let ignore = rule(PullEvent::Pushed, RuleAction::Ignore);
    let again = store
        .set_dispatch_rules("me/app", &[ignore.clone(), saved[0].clone()])
        .unwrap();
    assert_eq!(again[1].id, id);
    assert_ne!(again[0].id, id);
    // Another project cannot take it over.
    let stolen = store.set_dispatch_rules("me/other", &saved).unwrap();
    assert_ne!(stolen[0].id, id);
    // A deleted rule's id is not given again.
    store.set_dispatch_rules("me/app", &[]).unwrap();
    let fresh = store.set_dispatch_rules("me/app", &[ignore]).unwrap();
    assert_ne!(fresh[0].id, id);
}

#[test]
fn refuses_a_labeled_rule_without_its_label() {
    let (_dir, store) = store();
    let kept = rule(PullEvent::Opened, RuleAction::Takeover);
    store.set_dispatch_rules("me/app", &[kept]).unwrap();
    let blank = DispatchRule {
        label: Some(" ".into()),
        ..rule(PullEvent::Labeled, RuleAction::Babysit)
    };
    let error = store.set_dispatch_rules("me/app", &[blank]).unwrap_err();
    assert!(error.to_string().contains("needs its label"), "{error:#}");
    assert_eq!(
        store.dispatch_rules("me/app").unwrap().len(),
        1,
        "unchanged"
    );
}

#[test]
fn reads_only_known_events_and_actions() {
    let text = r#"{"event":"closed","action":"babysit"}"#;
    assert!(serde_json::from_str::<DispatchRule>(text).is_err());
    let text = r#"{"event":"opened","action":"review"}"#;
    assert!(serde_json::from_str::<DispatchRule>(text).is_err());
    let text = r#"{"event":"ready_for_review","action":"ignore"}"#;
    let read: DispatchRule = serde_json::from_str(text).unwrap();
    assert!(read.enabled, "on unless said otherwise");
    assert!(!read.include_drafts);
}

/// A database from before the table opens with it, empty, and keeps its
/// tickets.
#[test]
fn migrates_a_database_from_the_previous_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("amaru.db");
    let previous = crate::db::migrate::latest() - 1;
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(crate::db::SCHEMA).unwrap();
        crate::db::migrate::migrate_to(&conn, previous).unwrap();
        let has = |c: &Connection| {
            c.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'dispatch_rules'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
        };
        assert_eq!(has(&conn), 0);
    }
    let store = Store::open(&path).unwrap();
    assert!(store.dispatch_rules("me/app").unwrap().is_empty());
    let saved = store
        .set_dispatch_rules("me/app", &[rule(PullEvent::Opened, RuleAction::Babysit)])
        .unwrap();
    assert_eq!(saved.len(), 1);
    let conn = Connection::open(&path).unwrap();
    let version: usize = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, crate::db::migrate::latest());
}
