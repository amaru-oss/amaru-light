//! What a workflow ticket tells the user: the notifications its steps, requests
//! and end make.

use super::*;
use crate::{
    db::{Notification, NotificationFilter},
    notify::Kind,
};

fn all(fake: &Fake) -> Vec<Notification> {
    let store = &fake.svc.store;
    let mut all = store
        .notifications(NotificationFilter::All, None, 100)
        .unwrap();
    all.reverse();
    all
}

/// Every notification's kind, count and whether it is open, oldest first.
fn told(fake: &Fake) -> Vec<(Kind, i64, bool)> {
    let row = |n: &Notification| (n.kind, n.count, n.resolved_at.is_none());
    all(fake).iter().map(row).collect()
}

/// From claim to merge: nothing the agent does or a step says is told.
#[tokio::test]
async fn a_whole_ticket_tells_of_its_review_and_its_end() {
    for fake in [Fake::new("").await, Fake::jira().await] {
        map(&fake, "", DEFAULT_ID);
        let ticket = fake.drive(fake.claim(1).await).await;
        assert_eq!(told(&fake), [(Kind::Review, 1, true)]);
        assert!(all(&fake)[0].title.starts_with(&ticket.reference()));
        fake.forge.merge().await;
        poll_review(&fake.svc, ticket).await.unwrap();
        let expected = [(Kind::Review, 1, false), (Kind::Finished, 1, true)];
        assert_eq!(told(&fake), expected);
    }
}

#[tokio::test]
async fn a_question_and_the_block_for_it_are_one_alert() {
    let fake = Fake::new("").await;
    fake.step_results(&[ASKS]);
    let ticket = run_flow(&fake, &line()).await;
    assert_eq!(told(&fake), [(Kind::Question, 1, true)]);
    let run = last_run(&fake, &ticket);
    let request = open_request(&fake, &run);
    let alert = &all(&fake)[0];
    assert_eq!(alert.description, ticket.reason);
    assert_eq!(alert.title, "me/app#1 waits for an answer");
    assert_eq!(
        (alert.run_id, alert.step_id),
        (Some(run.id), Some(request.step_id))
    );
    let answered = json!({"answer": "Use v2"});
    answer(&fake.svc, request.id, &answered, "me")
        .await
        .unwrap();
    assert_eq!(told(&fake), [(Kind::Question, 1, false)]);
}

#[tokio::test]
async fn cancelling_or_rejecting_resolves_the_approval() {
    let fake = Fake::new("").await;
    let ticket = run_flow(&fake, &approve_then_b()).await;
    assert_eq!(told(&fake), [(Kind::Approval, 1, true)]);
    actions::cancel(&fake.svc, ticket.id).await.unwrap();
    assert_eq!(told(&fake), [(Kind::Approval, 1, false)]);

    let fake = Fake::new("").await;
    let ticket = run_flow(&fake, &approve_then_b()).await;
    let ticket = reject(&fake, &last_run(&fake, &ticket)).await;
    let expected = [(Kind::Approval, 1, false), (Kind::Blocked, 1, true)];
    assert_eq!(told(&fake), expected);
    assert_eq!(all(&fake)[1].description, ticket.reason);
}

/// The approval still waits when what blocked the ticket beside it is gone.
#[tokio::test]
async fn an_approval_beside_an_error_is_told_again_after_it() {
    let fake = Fake::new("").await;
    let id = publish(&fake, &approval_beside_b());
    map(&fake, "", &id);
    let fail = fake.dir.path().join("agent/fail");
    std::fs::write(&fail, "").unwrap();
    let ticket = drive_or_fail(&fake, fake.claim(1).await).await;
    assert_eq!(told(&fake), [(Kind::Blocked, 1, true)]);
    assert_eq!(all(&fake)[0].description, ticket.reason);
    std::fs::remove_file(&fail).unwrap();
    let ticket = actions::resume(&fake.svc, ticket.id, "web").await.unwrap();
    let expected = [(Kind::Blocked, 1, false), (Kind::Approval, 1, true)];
    assert_eq!(told(&fake), expected);
    fake.drive(ticket).await;
    assert_eq!(told(&fake), expected);
}

#[tokio::test]
async fn a_workflow_that_fails_leaves_one_alert() {
    let fake = Fake::new("").await;
    let flow = json!({
        "start": "a",
        "nodes": [agent("a", &json!({})), end("lost", "failure")],
        "edges": [edge("a", "lost")]
    });
    let ticket = run_flow(&fake, &flow).await;
    assert_eq!(ticket.state, State::Blocked);
    assert_eq!(told(&fake), [(Kind::Blocked, 1, true)]);
    assert_eq!(all(&fake)[0].description, ticket.reason);
}

#[tokio::test]
async fn an_adopted_pull_request_tells_of_its_review() {
    let fake = Fake::with_project("", "").await;
    let ticket = adopt_babysit(&fake).await;
    assert_eq!(ticket.state, State::AwaitingReview);
    assert_eq!(told(&fake), [(Kind::Review, 1, true)]);
}
