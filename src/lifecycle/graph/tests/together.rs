//! A ticket, its run and the events about them are saved together: a write that
//! fails in the middle leaves nothing behind, and the same action works later.

use super::*;

/// Run SQL on the daemon's database, behind the store's back.
fn sql(fake: &Fake, text: &str) {
    let db = fake.svc.settings.state_dir().join("amaru.db");
    let db = rusqlite::Connection::open(db).unwrap();
    db.execute_batch(text).unwrap();
}

/// Refuse a write, as in `UPDATE ON tickets`, until [`mend`].
fn break_write(fake: &Fake, write: &str) {
    sql(
        fake,
        &format!("CREATE TRIGGER broken BEFORE {write} BEGIN SELECT RAISE(ABORT, 'broken'); END;"),
    );
}

fn mend(fake: &Fake) {
    sql(fake, "DROP TRIGGER broken;");
}

/// All that is stored about the ticket's progress.
fn progress(fake: &Fake, id: i64) -> String {
    let store = &fake.svc.store;
    let ticket = stored(fake, id);
    let run = last_run(fake, &ticket);
    let steps = store.steps(run.id).unwrap();
    let requests = store.interventions(None, Some(run.id), false).unwrap();
    let events = store.events(id, 0).unwrap();
    format!("{ticket:#?}\n{run:#?}\n{steps:#?}\n{requests:#?}\n{events:#?}")
}

/// A ticket that waits for an approval, then runs agent `b`.
async fn waits_for_approval(fake: &Fake) -> (Ticket, i64) {
    let ticket = run_flow(fake, &approve_then_b()).await;
    assert_eq!(ticket.state, State::Blocked);
    let request = open_request(fake, &last_run(fake, &ticket));
    (ticket, request.id)
}

#[tokio::test]
async fn an_answer_the_ticket_does_not_take_is_not_recorded() {
    for approved in [true, false] {
        let fake = Fake::new("").await;
        let (ticket, request) = waits_for_approval(&fake).await;
        let before = progress(&fake, ticket.id);
        let response = json!({ "approved": approved });
        break_write(&fake, "UPDATE ON tickets");
        answer(&fake.svc, request, &response, "me")
            .await
            .unwrap_err();
        assert_eq!(progress(&fake, ticket.id), before, "approved: {approved}");

        mend(&fake);
        answer(&fake.svc, request, &response, "me").await.unwrap();
        let blocked = stored(&fake, ticket.id).state == State::Blocked;
        assert_eq!(blocked, !approved);
    }
}

#[tokio::test]
async fn a_cancel_the_run_does_not_take_is_not_recorded() {
    let fake = Fake::new("").await;
    let (ticket, _) = waits_for_approval(&fake).await;
    let before = progress(&fake, ticket.id);
    break_write(&fake, "UPDATE ON workflow_runs");
    actions::cancel(&fake.svc, ticket.id).await.unwrap_err();
    assert_eq!(progress(&fake, ticket.id), before);

    mend(&fake);
    let ticket = actions::cancel(&fake.svc, ticket.id).await.unwrap();
    assert_eq!(ticket.state, State::Cancelled);
    assert_eq!(last_run(&fake, &ticket).status, RunStatus::Cancelled);
}

#[tokio::test]
async fn a_merge_the_run_does_not_take_is_seen_at_the_next_poll() {
    let fake = Fake::new("").await;
    let ticket = fake.drive(fake.claim(1).await).await;
    fake.forge.merge().await;
    let before = progress(&fake, ticket.id);
    break_write(&fake, "UPDATE ON workflow_runs");
    poll_review(&fake.svc, stored(&fake, ticket.id))
        .await
        .unwrap_err();
    assert_eq!(progress(&fake, ticket.id), before);

    mend(&fake);
    let ticket = poll_review(&fake.svc, stored(&fake, ticket.id))
        .await
        .unwrap();
    assert_eq!(ticket.state, State::Done);
    assert_eq!(last_run(&fake, &ticket).status, RunStatus::Succeeded);
}

#[tokio::test]
async fn a_step_does_not_end_without_the_request_that_follows() {
    let fake = Fake::new("").await;
    let flow = chain(vec![agent("a", &json!({})), approval("approve")]);
    let id = publish(&fake, &flow);
    map(&fake, "", &id);
    break_write(&fake, "INSERT ON interventions");
    let mut job = Job::new(&fake.svc, fake.claim(1).await, None).unwrap();
    job.drive().await.unwrap_err();
    let ticket = job.into_ticket();
    let active: Vec<_> = steps(&fake, &last_run(&fake, &ticket));
    assert_eq!(active, [("a".into(), StepStatus::Running)]);

    mend(&fake);
    let ticket = fake.drive(stored(&fake, ticket.id)).await;
    assert_eq!(ticket.state, State::Blocked);
    let request = open_request(&fake, &last_run(&fake, &ticket));
    assert_eq!(request.node, "approve");
}

#[tokio::test]
async fn publishing_that_fails_midway_changes_nothing() {
    let fake = Fake::new("test -f fixed.txt").await;
    fake.step_results(&[STUCK]);
    let flow = chain(vec![
        agent("a", &json!({})),
        system("publish"),
        system("await_review"),
    ]);
    let ticket = run_flow(&fake, &flow).await;
    let before = progress(&fake, ticket.id);
    // The last thing written: the ticket, the step and its request come first.
    break_write(&fake, "INSERT ON events WHEN NEW.kind = 'STEP_FINISHED'");
    actions::publish(&fake.svc, ticket.id, "web")
        .await
        .unwrap_err();
    assert_eq!(progress(&fake, ticket.id), before);

    mend(&fake);
    let ticket = publish_work(&fake, &ticket).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    // The branch owed its checks, and got them.
    assert!(pushed(&fake, &ticket, "fixed.txt").await.is_some());
}

#[tokio::test]
async fn a_run_whose_request_was_answered_meanwhile_is_not_suspended() {
    let fake = Fake::new("").await;
    let (ticket, id) = waits_for_approval(&fake).await;
    let request = fake.svc.store.intervention(id).unwrap().unwrap();
    answer(&fake.svc, id, &json!({ "approved": true }), "me")
        .await
        .unwrap();
    suspend_for(&fake.svc, &request).unwrap();
    assert_eq!(last_run(&fake, &ticket).status, RunStatus::Running);
}

#[tokio::test]
async fn a_merge_that_is_not_saved_expires_no_guidance() {
    let fake = Fake::new("").await;
    let ticket = fake.drive(fake.claim(1).await).await;
    let store = &fake.svc.store;
    store
        .add_guidance(ticket.id, "me", "Rename it", None)
        .unwrap();
    fake.forge.merge().await;
    break_write(&fake, "UPDATE ON workflow_runs");
    let poll = || poll_review(&fake.svc, stored(&fake, ticket.id));
    poll().await.unwrap_err();
    assert!(!has_event(&fake, &ticket, "GUIDANCE_EXPIRED"));
    mend(&fake);
    poll().await.unwrap();
    assert!(has_event(&fake, &ticket, "GUIDANCE_EXPIRED"));
}
