use super::super::tests::{scheduler, settle};
use super::*;
use crate::{
    testing::{Fake, Merge},
    ticket::{Goal, State, Ticket},
};
use std::sync::Arc;

/// A project that takes backports, with the branches `3.x` and `4.x`, after its
/// first poll.
async fn taking() -> (Fake, Arc<Scheduler>) {
    let fake = Fake::with_project("", "backport: {enabled: true}\n").await;
    for branch in ["3.x", "4.x"] {
        fake.upstream_git(&["branch", branch, "main"])
            .await
            .unwrap();
    }
    let scheduler = scheduler(&fake, Intake::Autonomous);
    settle(&scheduler).await;
    (fake, scheduler)
}

fn tickets(fake: &Fake) -> Vec<Ticket> {
    fake.svc.store.recent(20).unwrap()
}

async fn merge(fake: &Fake, number: u64, labels: &[&str]) {
    let file = format!("file-{number}.txt");
    fake.push_pull(number, &file, "new").await;
    fake.merge_pull(number, Merge::Squash, labels).await;
}

#[tokio::test]
async fn each_label_of_a_merged_pull_request_gets_a_pull_request() {
    let (fake, scheduler) = taking().await;
    merge(&fake, 300, &["bug", "backport/3.x", "Backport/4.x"]).await;
    settle(&scheduler).await;
    settle(&scheduler).await;
    let found = tickets(&fake);
    assert_eq!(found.len(), 2, "one for each branch, once");
    for ticket in &found {
        assert_eq!(ticket.goal(), Goal::Backport);
        assert_eq!(ticket.state, State::AwaitingReview, "{ticket:?}");
        fake.agrees(ticket);
    }
    let mut bases: Vec<String> = (fake.forge.state().prs.iter())
        .map(|p| p.base.clone())
        .collect();
    bases.sort();
    assert_eq!(bases, ["3.x", "4.x"]);
}

#[tokio::test]
async fn a_finished_backport_does_not_come_back() {
    let (fake, scheduler) = taking().await;
    merge(&fake, 300, &["backport/3.x"]).await;
    settle(&scheduler).await;
    fake.forge.close();
    settle(&scheduler).await;
    settle(&scheduler).await;
    let found = tickets(&fake);
    assert_eq!(found.len(), 1);
    assert!(found[0].state.is_terminal(), "{:?}", found[0]);
    // A person can ask again, also with the old branch still there.
    let branch = ["3.x".to_owned()];
    let again = crate::actions::backport(&fake.svc, "me/app#300", &branch).await;
    assert_eq!(again.unwrap().len(), 1);
    settle(&scheduler).await;
    let state = fake.forge.state();
    assert_eq!(state.prs.len(), 2);
    drop(state);
    let newest = tickets(&fake).remove(0);
    assert_eq!(newest.state, State::AwaitingReview, "{newest:?}");
}

#[tokio::test]
async fn takes_only_what_merged_with_a_label_since_it_was_turned_on() {
    let (fake, scheduler) = taking().await;
    merge(&fake, 300, &["backport/3.x"]).await;
    fake.update_pull(300, |p| {
        let merged = p.merged.as_mut().unwrap();
        merged.at = "2026-01-01T00:00:00Z".into();
    });
    merge(&fake, 301, &["bug"]).await;
    merge(&fake, 302, &["backport/main"]).await;
    merge(&fake, 303, &["backport/3.x", "amaru:hold"]).await;
    fake.push_pull(304, "closed.txt", "new").await;
    fake.update_pull(304, |p| {
        p.open = false;
        p.labels = vec!["backport/3.x".into()];
    });
    settle(&scheduler).await;
    assert_eq!(tickets(&fake), []);
}

#[tokio::test]
async fn takes_nothing_unless_the_project_says_so() {
    let fake = Fake::new("").await;
    fake.upstream_git(&["branch", "3.x", "main"]).await.unwrap();
    let scheduler = scheduler(&fake, Intake::Autonomous);
    settle(&scheduler).await;
    merge(&fake, 300, &["backport/3.x"]).await;
    settle(&scheduler).await;
    assert_eq!(tickets(&fake), []);
    let since = fake.svc.store.backports_since("me/app").unwrap();
    assert_eq!(since, None);
}

/// Nothing on the merged pull request says that a ticket is blocked, so nothing
/// there may be read as if someone took it off.
#[tokio::test]
async fn a_blocked_backport_waits_for_a_person_without_repeating_itself() {
    let (fake, scheduler) = taking().await;
    merge(&fake, 300, &["backport/5.x", "backport/4.x"]).await;
    settle(&scheduler).await;
    settle(&scheduler).await;
    settle(&scheduler).await;
    let found = tickets(&fake);
    let on = |branch: &str| {
        let mut all = found.iter();
        all.find(|t| t.backport_to() == Some(branch)).unwrap()
    };
    assert_eq!(on("5.x").state, State::Blocked, "{found:?}");
    assert_eq!(on("4.x").state, State::AwaitingReview, "{found:?}");
    let said = |fake: &Fake| format!("{:?}", fake.forge.state().comments);
    assert_eq!(said(&fake).matches("no branch `5.x`").count(), 1);
    // Once the branch is there, going on is enough.
    fake.upstream_git(&["branch", "5.x", "main~1"])
        .await
        .unwrap();
    crate::actions::resume(&fake.svc, on("5.x").id, "web")
        .await
        .unwrap();
    settle(&scheduler).await;
    let states: Vec<State> = tickets(&fake).iter().map(|t| t.state).collect();
    assert_eq!(states, [State::AwaitingReview; 2]);
}
