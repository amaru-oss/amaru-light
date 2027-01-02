//! What each write of the store tells the pages.

use super::*;
use crate::{changes::Reader, db::UsageLimit, testing::told, ticket::Origin};
use chrono::Utc;
use futures_util::FutureExt;
use serde_json::json;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("amaru.db")).unwrap();
    (dir, store)
}

#[tokio::test]
async fn a_new_store_and_reads_tell_nothing() {
    let (_dir, store) = store();
    store.roles().unwrap();
    store.recent(5).unwrap();
    assert_eq!(told(&mut store.changes().read(None)).await, []);
}

#[tokio::test]
async fn tells_of_a_ticket_and_its_events_once_they_are_saved() {
    let (_dir, store) = store();
    let mut reader = store.changes().read(None);
    let mut ticket = store
        .claim("me/app", 4, "Title", Origin::Manual)
        .unwrap()
        .unwrap();
    let id = ticket.id;
    let events = |last| Notice::Events {
        ticket: id,
        last,
        changed: false,
        run: None,
        step: None,
    };
    let row = Notice::Ticket { id };
    assert_eq!(told(&mut reader).await, [events(1), row.clone()]);
    store.event(id, "NOTE", &json!({})).unwrap();
    assert_eq!(told(&mut reader).await, [events(2)]);
    store.add_guidance(id, "web", "text", None).unwrap();
    assert_eq!(told(&mut reader).await, std::slice::from_ref(&row));
    // Nothing is told while the transaction is open: the page would read
    // the old data.
    store
        .together(|| {
            store.save(&mut ticket)?;
            assert!(reader.next().now_or_never().is_none());
            store.event(id, "NOTE", &json!({}))
        })
        .unwrap();
    assert_eq!(told(&mut reader).await, [events(3), row]);
}

/// Told once the event is saved, with no text.
#[tokio::test]
async fn tells_of_a_notification_and_of_reading_it() {
    let (_dir, store) = store();
    let claimed = store.claim("me/app", 4, "Title", Origin::Manual);
    let id = claimed.unwrap().unwrap().id;
    let mut reader = store.changes().read(None);
    told(&mut reader).await;
    store.event(id, "STATE", &json!({"to": "DONE"})).unwrap();
    let all = told(&mut reader).await;
    assert!(all.contains(&Notice::Notifications), "{all:?}");
    store.read_notifications(1).unwrap();
    let read = told(&mut reader).await;
    assert_eq!(read, [Notice::Notifications]);
    let text = serde_json::to_string(&read).unwrap();
    assert_eq!(text, r#"[{"kind":"notifications"}]"#);
    store.read_notifications(1).unwrap();
    assert_eq!(told(&mut reader).await, [], "nothing changed");
}

/// The `last` and `changed` of the notices of events.
async fn told_events(reader: &mut Reader) -> Vec<(i64, bool)> {
    let told = told(reader).await.into_iter();
    told.filter_map(|n| match n {
        Notice::Events { last, changed, .. } => Some((last, changed)),
        _ => None,
    })
    .collect()
}

/// A page that has the event must know that reading only newer ones is not
/// enough.
#[tokio::test]
async fn tells_an_event_that_changed_from_a_new_one() {
    let (_dir, store) = store();
    let mut reader = store.changes().read(None);
    let claimed = store.claim("me/app", 4, "Title", Origin::Manual);
    let id = claimed.unwrap().unwrap().id;
    let tool = |id| json!({"tool_use_id": id});
    let output = json!({"output": "ok"});
    store.event(id, "AGENT_TOOL", &tool("t1")).unwrap();
    store.event(id, "NOTE", &json!({})).unwrap();
    assert!(store.patch_tool_event(id, Some("t1"), &output).unwrap());
    let expected = [(1, false), (2, false), (3, false), (2, true)];
    assert_eq!(told_events(&mut reader).await, expected);
    // Added and changed before it was told: no page has the older one.
    store
        .together(|| {
            store.event(id, "AGENT_TOOL", &tool("t2"))?;
            store.patch_tool_event(id, Some("t2"), &output)
        })
        .unwrap();
    assert_eq!(told_events(&mut reader).await, [(4, false)]);
}

#[tokio::test]
async fn tells_of_costs_cron_jobs_and_settings_by_kind() {
    let (_dir, store) = store();
    let mut reader = store.changes().read(None);
    let spec = json!({"name": "n", "schedule": "* * * * *", "type": "shell", "config": {}});
    let job = store
        .create_cron_job(&serde_json::from_value(spec).unwrap())
        .unwrap();
    let cron = Notice::Cron { id: Some(job.id) };
    assert_eq!(told(&mut reader).await, std::slice::from_ref(&cron));
    store.cron_log_start(job.id).unwrap();
    assert_eq!(told(&mut reader).await, [cron]);
    store.set_secret("KEY", "value").unwrap();
    let told_secret = told(&mut reader).await;
    let what = Config::Secrets;
    assert_eq!(told_secret, [Notice::Config { what }]);
    let text = serde_json::to_string(&told_secret).unwrap();
    assert_eq!(text, r#"[{"kind":"config","what":"secrets"}]"#);
    // The scheduler's own note is not on the page.
    store.set_reviews_since("me/app", Some("2026")).unwrap();
    assert_eq!(told(&mut reader).await, []);
    store.complete_setup("skipped").unwrap();
    let what = Config::Settings;
    assert_eq!(told(&mut reader).await, [Notice::Config { what }]);
}

/// An open page reloads the dispatch rules when another one saves them: each
/// of its actions sends the whole list, which would put back what it missed.
#[tokio::test]
async fn tells_of_changed_dispatch_rules() {
    use crate::db::dispatch::{DispatchRule, PullEvent, RuleAction};
    let (_dir, store) = store();
    let mut reader = store.changes().read(None);
    let rule = DispatchRule {
        id: None,
        event: PullEvent::Opened,
        label: None,
        authors: Vec::new(),
        include_drafts: false,
        base: None,
        action: RuleAction::Takeover,
        enabled: true,
    };
    store.set_dispatch_rules("me/app", &[rule]).unwrap();
    let what = Config::Workflows;
    assert_eq!(told(&mut reader).await, [Notice::Config { what }]);
}

/// Clearing a limit deletes its row, so there is no key left to read.
#[tokio::test]
async fn tells_of_a_usage_limit_when_it_is_hit_and_when_it_is_cleared() {
    let (_dir, store) = store();
    let mut reader = store.changes().read(None);
    let limit = UsageLimit {
        account: "claude".into(),
        name: "Claude".into(),
        message: "You've hit your limit".into(),
        hit_at: Utc::now(),
        resets_at: None,
        until: Utc::now(),
    };
    let what = Config::Settings;
    store.save_usage_limit(&limit).unwrap();
    assert_eq!(told(&mut reader).await, [Notice::Config { what }], "hit");
    assert!(store.clear_usage_limit("claude").unwrap());
    let cleared = told(&mut reader).await;
    assert_eq!(cleared, [Notice::Config { what }], "cleared");
    assert!(!store.clear_usage_limit("claude").unwrap());
    assert_eq!(told(&mut reader).await, [], "there was none to clear");
}

/// The command line opens the same database from another process.
#[tokio::test]
async fn tells_when_another_process_wrote() {
    let (dir, store) = store();
    let mut reader = store.changes().read(None);
    let other = Store::open(&dir.path().join("amaru.db")).unwrap();
    other.recent(5).unwrap();
    store.tell_others_changes().unwrap();
    assert_eq!(told(&mut reader).await, [], "it only read");
    other.claim("me/app", 4, "Title", Origin::Manual).unwrap();
    store.tell_others_changes().unwrap();
    store.tell_others_changes().unwrap();
    assert_eq!(told(&mut reader).await, [Notice::Resync]);
}
