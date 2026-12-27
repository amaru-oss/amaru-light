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

/// The steps after the review that take no time are part of the run's history.
#[tokio::test]
async fn a_merge_records_the_way_to_the_end() {
    let fake = Fake::new("").await;
    let ticket = fake.drive(fake.claim(1).await).await;
    fake.forge.merge().await;
    let ticket = poll_review(&fake.svc, ticket).await.unwrap();
    let names = names(&fake, &last_run(&fake, &ticket));
    assert!(
        names.ends_with(&["await_review", "review_result", "merged"].map(str::to_owned)),
        "{names:?}"
    );
}

/// The first job ends the run of a workflow with nothing to do, and its ticket.
#[tokio::test]
async fn a_workflow_that_ends_at_once_runs_once() {
    let ends = [
        ("success", RunStatus::Succeeded, State::Done),
        ("failure", RunStatus::Failed, State::Blocked),
        ("cancelled", RunStatus::Cancelled, State::Cancelled),
    ];
    for (result, status, state) in ends {
        let fake = Fake::new("").await;
        let flow = json!({ "start": "end", "nodes": [end("end", result)], "edges": [] });
        let ticket = run_flow(&fake, &flow).await;
        assert_eq!(ticket.state, state, "{:?}", ticket.reason);
        let ticket = fake.drive(ticket).await;
        assert_eq!(ticket.state, state);
        let runs = runs(&fake, &ticket);
        assert_eq!(runs.len(), 1, "{result}");
        assert_eq!(runs[0].status, status);
        assert_eq!(steps(&fake, &runs[0]), [("end".into(), StepStatus::Done)]);
    }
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
async fn a_ticket_is_not_blocked_for_a_request_answered_meanwhile() {
    let fake = Fake::new("").await;
    let (ticket, id) = waits_for_approval(&fake).await;
    let request = fake.svc.store.intervention(id).unwrap().unwrap();
    answer(&fake.svc, id, &json!({ "approved": true }), "me")
        .await
        .unwrap();
    let refused = suspend_for(&fake.svc, &request).unwrap_err();
    assert!(refused.is::<crate::db::Conflict>(), "{refused:#}");
    assert_eq!(last_run(&fake, &ticket).status, RunStatus::Running);
}

/// A daemon that stops between the two would start the workflow over.
#[tokio::test]
async fn a_run_does_not_end_without_its_ticket() {
    for (result, state) in [
        ("success", State::Done),
        ("failure", State::Blocked),
        ("cancelled", State::Cancelled),
    ] {
        let fake = Fake::new("").await;
        let flow = json!({
            "start": "a",
            "nodes": [agent("a", &json!({})), end("stop", result)],
            "edges": [edge("a", "stop")]
        });
        let id = publish(&fake, &flow);
        map(&fake, "", &id);
        // The last thing written.
        break_write(
            &fake,
            "INSERT ON events WHEN NEW.kind = 'STATE' AND NEW.payload NOT LIKE '%\"to\":\"PREPARING\"%' \
             AND NEW.payload NOT LIKE '%\"to\":\"IMPLEMENTING\"%'",
        );
        let mut job = Job::new(&fake.svc, fake.claim(1).await, None).unwrap();
        job.drive().await.unwrap_err();
        let ticket = stored(&fake, job.into_ticket().id);
        assert_eq!(ticket.state, State::Implementing);
        assert!(last_run(&fake, &ticket).status.is_active(), "{result}");

        mend(&fake);
        let ticket = fake.drive(ticket).await;
        assert_eq!(ticket.state, state, "{:?}", ticket.reason);
        assert_eq!(runs(&fake, &ticket).len(), 1, "{result}");
    }
}

/// The answer leads to the end of the workflow. The run waits for the job that
/// ends it with its ticket.
#[tokio::test]
async fn an_answer_that_ends_the_run_leaves_the_end_to_the_job() {
    let fake = Fake::new("").await;
    let ticket = run_flow(&fake, &chain(vec![approval("approve")])).await;
    let request = open_request(&fake, &last_run(&fake, &ticket)).id;
    answer(&fake.svc, request, &json!({ "approved": true }), "me")
        .await
        .unwrap();
    let ticket = stored(&fake, ticket.id);
    assert_eq!(ticket.state, State::Implementing);
    let run = last_run(&fake, &ticket);
    assert!(run.status.is_active());
    fake.agrees(&ticket);
    let ticket = fake.drive(ticket).await;
    assert_eq!(ticket.state, State::Done);
    fake.agrees(&ticket);
    assert_eq!(last_run(&fake, &ticket).status, RunStatus::Succeeded);
}

/// The other branch reaches a join that takes any of them before a job ends the
/// run: the "no" still counts.
#[tokio::test]
async fn a_rejection_is_not_lost_to_a_branch_that_arrives_first() {
    let fake = Fake::new("").await;
    let flow = json!({
        "start": "f",
        "nodes": [{"id": "f", "name": "f", "kind": "fork"}, approval("one"), approval("two"),
                  {"id": "j", "name": "j", "kind": "join", "policy": "any"},
                  agent("b", &json!({})), end("done", "success")],
        "edges": [edge("f", "one"), edge("f", "two"), edge("one", "j"), edge("two", "j"),
                  edge("j", "b"), edge("b", "done")]
    });
    let mut ticket = run_flow(&fake, &flow).await;
    let run = last_run(&fake, &ticket);
    fake.unblock(&mut ticket);
    let store = &fake.svc.store;
    let open = store.interventions(None, Some(run.id), true).unwrap();
    for (request, approved) in open.iter().zip([false, true]) {
        let response = json!({ "approved": approved });
        answer(&fake.svc, request.id, &response, "me")
            .await
            .unwrap();
    }
    let ticket = fake.drive(stored(&fake, ticket.id)).await;
    assert_eq!(ticket.state, State::Blocked);
    let reason = ticket.reason.clone().unwrap();
    assert!(reason.contains("rejected"), "{reason}");
    assert_eq!(last_run(&fake, &ticket).status, RunStatus::Cancelled);
    assert!(fake.prompts().is_empty(), "agent `b` ran");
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

#[tokio::test]
async fn unblocking_settles_the_request_before_a_job_takes_the_ticket() {
    for guided in [false, true] {
        let fake = Fake::new("").await;
        fake.step_results(&[STUCK]);
        let ticket = run_flow(&fake, &chain(vec![agent("a", &json!({}))])).await;
        let run = last_run(&fake, &ticket);
        assert_eq!(run.status, RunStatus::Suspended);
        let id = ticket.id;
        if guided {
            actions::guide(&fake.svc, id, "Use v2", "me").await.unwrap();
        } else {
            actions::resume(&fake.svc, id, "web").await.unwrap();
        }
        let run = last_run(&fake, &ticket);
        assert_eq!((run.status, run.waiting), (RunStatus::Running, false));
        let steps = steps(&fake, &run);
        let attempts = [StepStatus::Failed, StepStatus::Pending];
        assert_eq!(steps, attempts.map(|s| ("a".to_owned(), s)));
        fake.agrees(&stored(&fake, id));
        let ticket = fake.drive(stored(&fake, id)).await;
        assert_eq!(ticket.state, State::Done);
        assert_eq!(fake.prompts().len(), 2, "guided: {guided}");
    }
}

/// Guidance or a skip whose unblock fails leaves nothing behind for a later
/// unblock to act on.
#[tokio::test]
async fn what_a_person_asked_for_is_kept_only_with_the_unblock() {
    let fake = Fake::new("exit 1").await;
    let ticket = fake.drive(fake.claim(1).await).await;
    assert_eq!(ticket.blocked_from, Some(State::Checking));
    let before = progress(&fake, ticket.id);
    let store = &fake.svc.store;
    let left = |id| {
        (
            store.pending_guidance(id).unwrap().len(),
            progress(&fake, id),
        )
    };

    break_write(&fake, "UPDATE ON interventions");
    let guided = actions::guide(&fake.svc, ticket.id, "Use v2", "me").await;
    guided.unwrap_err();
    assert_eq!(left(ticket.id), (0, before.clone()));
    let skipped = actions::skip_checks(&fake.svc, ticket.id, "me").await;
    skipped.unwrap_err();
    assert_eq!(left(ticket.id), (0, before));

    mend(&fake);
    let ticket = actions::resume(&fake.svc, ticket.id, "web").await.unwrap();
    let ticket = fake.drive(ticket).await;
    assert_eq!(ticket.state, State::Blocked, "the checks ran again");
    assert_eq!(ticket.blocked_from, Some(State::Checking));
}

/// Approving one branch is no answer to the question an agent asked on another.
#[tokio::test]
async fn an_answer_leaves_the_other_requests_open() {
    let fake = Fake::new("").await;
    fake.step_results(&[ASKS]);
    let ticket = run_flow(&fake, &approval_beside_b()).await;
    let run = last_run(&fake, &ticket);
    let open = || {
        let store = &fake.svc.store;
        store.interventions(None, Some(run.id), true).unwrap()
    };
    let request = |kind| open().into_iter().find(|i| i.kind == kind).unwrap();
    let approval = request(InterventionKind::Approval).id;
    let question = request(InterventionKind::Question).id;
    answer(&fake.svc, approval, &json!({ "approved": true }), "me")
        .await
        .unwrap();
    let ticket = fake.drive(stored(&fake, ticket.id)).await;
    assert_eq!(ticket.state, State::Blocked);
    assert!(ticket.reason.unwrap().contains("Which API?"));
    assert_eq!(open().iter().map(|i| i.id).collect::<Vec<_>>(), [question]);
    assert!(steps(&fake, &run).contains(&("b".into(), StepStatus::Waiting)));
    assert_eq!(fake.prompts().len(), 1, "b was not asked to go on");

    let answered = json!({ "text": "v2" });
    answer(&fake.svc, question, &answered, "me").await.unwrap();
    let ticket = fake.drive(stored(&fake, ticket.id)).await;
    assert_eq!(ticket.state, State::Done, "{:?}", ticket.reason);
}

/// Cancelled while it published an approved round: that approval is used up, so
/// guidance does not go straight to another round.
#[tokio::test]
async fn an_approval_whose_work_is_done_does_not_count_again() {
    let fake = Fake::new("").await;
    let ticket = run_flow(&fake, &approved_rounds()).await;
    let ticket = Box::pin(review_round(&fake, ticket)).await;
    let request = open_request(&fake, &last_run(&fake, &ticket)).id;
    answer(&fake.svc, request, &json!({ "approved": true }), "me")
        .await
        .unwrap();
    let ticket = fake.drive(stored(&fake, ticket.id)).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    actions::cancel(&fake.svc, ticket.id).await.unwrap();
    sql(
        &fake,
        "DELETE FROM step_runs WHERE id > (SELECT MAX(id) FROM step_runs WHERE node_id = 'publish');
         UPDATE step_runs SET status = 'cancelled'
         WHERE id = (SELECT MAX(id) FROM step_runs);",
    );
    let guided = actions::guide(&fake.svc, ticket.id, "Use v2", "me");
    let ticket = fake.drive(guided.await.unwrap()).await;
    let first = &names(&fake, &last_run(&fake, &ticket))[0];
    assert_ne!(first, "address_review");
}

/// The comparison sees a ticket that is still blocked for a request while its
/// run has work, or when the request is gone. One blocked by an error is its own
/// business.
#[tokio::test]
async fn a_ticket_blocked_for_a_request_is_compared_with_its_run() {
    let fake = Fake::new("").await;
    let ticket = run_flow(&fake, &approval_beside_b()).await;
    let said = |ticket: &Ticket| disagreement(&fake.svc, ticket).unwrap();
    assert_eq!(said(&ticket), None);

    let b = "UPDATE step_runs SET status = 'pending', outcome = NULL WHERE node_id = 'b'";
    sql(&fake, b);
    assert_eq!(said(&ticket), Some(State::Implementing));
    let mut failed = ticket.clone();
    failed.reason = Some("the agent failed".into());
    assert_eq!(said(&failed), None);

    sql(
        &fake,
        "UPDATE step_runs SET status = 'done' WHERE node_id = 'b'",
    );
    assert_eq!(said(&ticket), None);
    sql(&fake, "UPDATE interventions SET status = 'answered'");
    assert_eq!(said(&ticket), Some(State::Implementing));
}

/// An optional form right after an approval: approving is no answer to it.
#[tokio::test]
async fn an_answer_does_not_answer_what_it_leads_to() {
    let fake = Fake::new("").await;
    let mut ask = form("ask");
    ask["fields"][0]["required"] = json!(false);
    let flow = chain(vec![agent("a", &json!({})), approval("approve"), ask]);
    let ticket = run_flow(&fake, &flow).await;
    let request = open_request(&fake, &last_run(&fake, &ticket));
    answer(&fake.svc, request.id, &json!({"approved": true}), "me")
        .await
        .unwrap();
    let ticket = fake.drive(stored(&fake, ticket.id)).await;
    assert_eq!(ticket.state, State::Blocked);
    let request = open_request(&fake, &last_run(&fake, &ticket));
    assert_eq!(request.node, "ask");
}

/// The daemon stopped after a step asked and before the ticket was blocked for
/// it: nobody answered, so the question stays.
#[tokio::test]
async fn a_restart_does_not_answer_a_question() {
    let fake = Fake::new("").await;
    fake.step_results(&[STUCK]);
    let mut ticket = run_flow(&fake, &chain(vec![agent("a", &json!({}))])).await;
    let request = open_request(&fake, &last_run(&fake, &ticket)).id;
    ticket.state = State::Implementing;
    ticket.blocked_from = None;
    let ticket = fake.drive(ticket).await;
    assert_eq!(ticket.state, State::Blocked);
    assert_eq!(open_request(&fake, &last_run(&fake, &ticket)).id, request);
    assert_eq!(fake.prompts().len(), 1);
}

/// An older daemon published the step before an approval and left asking for the
/// approval to the next job.
#[tokio::test]
async fn a_step_an_older_daemon_did_not_ask_for_is_asked() {
    let fake = Fake::new("").await;
    let (mut ticket, _) = waits_for_approval(&fake).await;
    sql(
        &fake,
        "DELETE FROM interventions; UPDATE workflow_runs SET status = 'running';",
    );
    ticket.state = State::Implementing;
    ticket.blocked_from = None;
    let ticket = fake.drive(ticket).await;
    assert_eq!(ticket.state, State::Blocked);
    let request = open_request(&fake, &last_run(&fake, &ticket));
    assert_eq!(request.node, "approve");
}

/// Checks on a branch beside the review wait show as `CHECKING`, the state
/// guidance puts a reviewed ticket in too, but here the review waits on.
#[tokio::test]
async fn checks_beside_a_review_wait_do_not_end_it() {
    let fake = Fake::new("").await;
    let beside = [approval("approve"), system("run_checks")];
    let (_, ticket) = Box::pin(stacked_beside(&fake, &beside)).await;
    let request = open_request(&fake, &last_run(&fake, &ticket)).id;
    answer(&fake.svc, request, &json!({"approved": true}), "me")
        .await
        .unwrap();
    // A daemon that stopped during the checks leaves the ticket like this.
    let mut ticket = stored(&fake, ticket.id);
    ticket.state = State::Checking;
    let ticket = fake.drive(ticket).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    let steps = steps(&fake, &last_run(&fake, &ticket));
    assert!(steps.contains(&("run_checks".into(), StepStatus::Done)));
    assert!(steps.contains(&("await_review".into(), StepStatus::Waiting)));
}
