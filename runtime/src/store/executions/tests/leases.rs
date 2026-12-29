//! Leases, with a clock that the tests set.

use super::*;
use crate::{
    domain::{Claim, Lease, Leases, Lost, Reported},
    scheduler::Sweep,
};
use chrono::TimeDelta;

const NOT_HELD: &str = "this Host does not hold the attempt any more";

/// `seconds` after a time that is long over.
fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + TimeDelta::seconds(seconds)
}

/// A minute from then.
fn minute(seconds: i64) -> (DateTime<Utc>, TimeDelta) {
    (at(seconds), TimeDelta::minutes(1))
}

/// A second Host. The API to add one is not there yet.
async fn remote(db: &Database) -> String {
    const ADD: &str =
        "INSERT INTO hosts (id, name, embedded, created_at) VALUES ('far', 'Far', $1, $2)";
    with_pool!(db, write, pool => {
        let add = sqlx::query(ADD).bind(false).bind(Utc::now());
        add.execute(pool).await.map(drop)
    })
    .unwrap();
    "far".to_owned()
}

async fn number(db: &Database, id: &str, step: &str) -> i64 {
    let all = get(db, id).await.execution.attempts;
    all.iter().rfind(|one| one.step == step).unwrap().number
}

async fn lease(db: &Database, id: &str, step: &str, host: &str, seconds: i64) -> Lease {
    let of = (id, number(db, id, step).await);
    let lease = db.lease(of, host, &graph::stored, minute(seconds)).await;
    lease.unwrap()
}

async fn begun(db: &Database, id: &str, step: &str, host: &str) -> Claim {
    let claim = lease(db, id, step, host, 0).await.claim;
    db.started(&claim, &graph::stored, (at(1), None))
        .await
        .unwrap();
    claim
}

async fn report(db: &Database, claim: &Claim, summary: &str, seconds: i64) -> Reported {
    let outcome = Outcome {
        summary: summary.into(),
        ..Outcome::of(OutcomeKind::Completed)
    };
    let reported = db.report(claim, &outcome, &graph::stored, at(seconds));
    reported.await.unwrap()
}

async fn end_lost(db: &Database, lost: Lost<'_>, seconds: i64) -> usize {
    let ended = db.end_lost(lost, &graph::stored, at(seconds)).await;
    let ended = ended.unwrap();
    assert!(ended.problems.is_empty(), "{ended:?}");
    ended.count
}

async fn state(db: &Database, id: &str, step: &str) -> StepState {
    let all = get(db, id).await.execution.attempts;
    all.iter().rfind(|one| one.step == step).unwrap().state
}

/// Cancel it. It is over at the latest when the Leases are.
async fn finish(db: &Database, id: &str) {
    cancel(db, id).await;
    end_lost(db, Lost::Expired, 1_000_000).await;
    assert_eq!(get(db, id).await.execution.state, ExecutionState::Cancelled);
}

async fn stale(db: &Database) -> Vec<(i64, String)> {
    const ALL: &str = "SELECT fencing, outcome FROM stale_results ORDER BY fencing";
    with_pool!(db, read, pool => sqlx::query_as(ALL).fetch_all(pool).await).unwrap()
}

fn is_not_held<T>(result: &Result<T, Refusal>) -> bool {
    matches!(result, Err(Refusal::Conflict(NOT_HELD)))
}

/// LK-02: a result with an old number is recorded and changes nothing, also when
/// the same Host has the new one.
async fn an_old_result_changes_nothing(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let old = lease(db, &id, "a", here, 0).await.claim;
    db.release(&old, &graph::stored, at(1)).await.unwrap();
    let new = begun(db, &id, "a", here).await;
    assert_eq!((old.fencing, new.fencing), (1, 2));
    // Another Step has numbers of its own.
    assert_eq!(lease(db, &id, "b", here, 0).await.claim.fencing, 1);
    let before = get(db, &id).await;
    assert_eq!(report(db, &old, "old", 2).await, Reported::Stale);
    assert!(is_not_held(
        &db.started(&old, &graph::stored, (at(2), None)).await
    ));
    // The right number does not help another Host.
    let other = Claim {
        host: "far".to_owned(),
        ..new.clone()
    };
    assert!(is_not_held(
        &db.release(&other, &graph::stored, at(2)).await
    ));
    assert_eq!(get(db, &id).await, before);
    let stale = stale(db).await;
    assert_eq!((stale.len(), stale[0].0), (1, 1));
    assert!(stale[0].1.contains("old"));
    assert_eq!(report(db, &new, "new", 2).await, Reported::Accepted);
    assert_eq!(report(db, &old, "new", 2).await, Reported::Stale);
    finish(db, &id).await;
}

async fn retry(db: &Database, id: &str, step: &str) {
    let retry = |_: &Graph, it: &mut Execution| {
        let done = it.retry_step(step);
        done.map_err(|e: NotNow| Refusal::Failed(format!("{e:?}").into()))
    };
    let kept = Executions::change(db, id, &graph::stored, &retry).await;
    kept.unwrap();
}

/// Another Host has the attempt now. The first one still ends its work.
async fn a_result_after_another_host_took_over(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let old = begun(db, &id, "a", "far").await;
    // The numbers go on in the next attempt at the Step.
    end_lost(db, Lost::Host("far"), 2).await;
    retry(db, &id, "a").await;
    let given = lease(db, &id, "a", "far", 3).await.claim;
    db.release(&given, &graph::stored, at(3)).await.unwrap();
    let new = lease(db, &id, "a", here, 3).await.claim;
    db.started(&new, &graph::stored, (at(3), None))
        .await
        .unwrap();
    assert_eq!((old.fencing, given.fencing, new.fencing), (1, 2, 3));
    let before = get(db, &id).await;
    let known = stale(db).await.len();
    assert_eq!(report(db, &old, "x", 4).await, Reported::Stale);
    assert_eq!(report(db, &given, "x", 4).await, Reported::Stale);
    assert_eq!(get(db, &id).await, before);
    assert_eq!(report(db, &new, "x", 4).await, Reported::Accepted);
    assert_eq!(report(db, &given, "x", 5).await, Reported::Stale);
    assert_eq!(stale(db).await.len(), known + 2);
    finish(db, &id).await;
}

/// Nobody gave out these, so there is nothing to keep.
async fn a_made_up_lease_leaves_nothing(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let claim = begun(db, &id, "a", here).await;
    let known = stale(db).await.len();
    for (host, fencing) in [(here, 7), ("far", claim.fencing), ("nobody", 1)] {
        let made_up = Claim {
            host: host.to_owned(),
            fencing,
            ..claim.clone()
        };
        let outcome = Outcome::of(OutcomeKind::Completed);
        let reported = db.report(&made_up, &outcome, &graph::stored, at(2));
        assert!(is_not_held(&reported.await));
    }
    assert_eq!(stale(db).await.len(), known);
    finish(db, &id).await;
}

async fn set_graph(db: &Database, id: &str, graph: &str) {
    const SET: &str = "UPDATE executions SET graph = $1 WHERE id = $2";
    with_pool!(db, write, pool => {
        sqlx::query(SET).bind(graph).bind(id).execute(pool).await.map(drop)
    })
    .unwrap();
}

/// One that cannot be read does not keep the others.
async fn a_broken_execution_is_named(db: &Database, project: &str, here: &str) {
    let (broken, good) = (start(db, project).await, start(db, project).await);
    let graph = get(db, &broken).await.graph;
    begun(db, &broken, "a", here).await;
    // Its id is later, so the broken one comes first.
    lease(db, &good, "a", here, 1).await;
    set_graph(db, &broken, "{}").await;
    let ended = db.end_lost(Lost::Host(here), &graph::stored, at(2)).await;
    let ended = ended.unwrap();
    assert_eq!((ended.count, ended.problems.len()), (1, 1));
    assert_eq!(ended.problems[0].0, broken);
    set_graph(db, &broken, &graph).await;
    finish(db, &broken).await;
    finish(db, &good).await;
}

/// The Host did not hear that its result was taken, and sends it again.
async fn a_result_counts_once(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let claim = begun(db, &id, "a", here).await;
    let (one, two) = tokio::join!(report(db, &claim, "x", 2), report(db, &claim, "x", 2));
    let both = [one, two];
    assert!(both.contains(&Reported::Accepted) && both.contains(&Reported::Again));
    // Another text under the same number is not what was taken.
    assert_eq!(report(db, &claim, "y", 2).await, Reported::Stale);
    let kept = get(db, &id).await;
    let outcome = kept.execution.attempts[1].outcome.as_ref().unwrap();
    assert_eq!(outcome.summary, "x");
    assert!(is_not_held(&db.renew(&claim, minute(2)).await));
    finish(db, &id).await;
}

async fn two_renewals_at_once_give_one_lease(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let claim = begun(db, &id, "a", here).await;
    let (one, two) = tokio::join!(db.renew(&claim, minute(30)), db.renew(&claim, minute(40)));
    assert!(one.unwrap() <= at(100));
    assert_eq!(two.unwrap(), at(100));
    // The clock went back: the Lease does not get shorter.
    assert_eq!(db.renew(&claim, minute(-500)).await.unwrap(), at(100));
    assert_eq!(end_lost(db, Lost::Expired, 99).await, 0);
    assert_eq!(report(db, &claim, "", 99).await, Reported::Accepted);
    finish(db, &id).await;
}

/// The clock jumps past the end. Nobody ended the Lease yet, and it is over.
async fn a_lease_that_ended_stays_so(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let ran = begun(db, &id, "a", here).await;
    let waited = lease(db, &id, "b", "far", 0).await.claim;
    assert!(is_not_held(&db.renew(&ran, minute(60)).await));
    assert_eq!(report(db, &ran, "late", 60).await, Reported::Stale);
    assert_eq!(state(db, &id, "a").await, StepState::Running);
    assert_eq!(end_lost(db, Lost::Expired, 60).await, 2);
    assert_eq!(end_lost(db, Lost::Expired, 60).await, 0);
    assert_eq!(state(db, &id, "a").await, StepState::Interrupted);
    assert_eq!(state(db, &id, "b").await, StepState::Queued);
    // And the clock goes back.
    assert!(is_not_held(&db.renew(&ran, minute(5)).await));
    assert!(is_not_held(
        &db.started(&waited, &graph::stored, (at(5), None)).await
    ));
    finish(db, &id).await;
}

async fn a_lost_host_loses_only_its_own(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    begun(db, &id, "a", here).await;
    let far = begun(db, &id, "b", "far").await;
    assert_eq!(end_lost(db, Lost::Host(here), 2).await, 1);
    assert_eq!(state(db, &id, "a").await, StepState::Interrupted);
    assert_eq!(report(db, &far, "", 3).await, Reported::Accepted);
    finish(db, &id).await;
}

/// It was told to stop, and is over when its Host says so, or is lost.
async fn a_cancelled_step_keeps_its_lease(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let claim = begun(db, &id, "a", here).await;
    assert_eq!(
        cancel(db, &id).await.execution.state,
        ExecutionState::Running
    );
    assert!(db.renew(&claim, minute(2)).await.is_ok());
    assert_eq!(end_lost(db, Lost::Host(here), 3).await, 1);
    assert_eq!(
        get(db, &id).await.execution.state,
        ExecutionState::Cancelled
    );
}

/// A change that says nothing of a Lease ends it too.
async fn a_step_that_is_out_of_time_has_no_lease(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let claim = begun(db, &id, "a", here).await;
    say_and_read(db, &id, "a", Signal::TimeOut).await;
    assert!(is_not_held(&db.renew(&claim, minute(2)).await));
    assert_eq!(report(db, &claim, "", 2).await, Reported::Stale);
    finish(db, &id).await;
}

/// The renewal or the end comes first, and the other one sees that.
async fn a_renewal_and_an_end_do_not_mix(db: &Database, project: &str, here: &str) {
    for _ in 0..20 {
        let id = start(db, project).await;
        let claim = begun(db, &id, "a", here).await;
        let (renewed, ended) = tokio::join!(
            db.renew(&claim, minute(59)),
            db.end_lost(Lost::Expired, &graph::stored, at(60))
        );
        assert_ne!(renewed.is_ok(), ended.unwrap().count == 1);
        end_lost(db, Lost::Host(here), 60).await;
        finish(db, &id).await;
    }
}

/// Renewing does not help, and a Step without a limit goes on.
async fn a_step_that_takes_too_long_times_out(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let claim = lease(db, &id, "a", here, 0).await.claim;
    let limit = (at(1), Some(TimeDelta::seconds(50)));
    db.started(&claim, &graph::stored, limit).await.unwrap();
    let free = begun(db, &id, "b", here).await;
    for one in [&claim, &free] {
        db.renew(one, minute(40)).await.unwrap();
    }
    assert_eq!(end_lost(db, Lost::Overdue, 50).await, 0);
    assert_eq!(end_lost(db, Lost::Overdue, 51).await, 1);
    assert_eq!(state(db, &id, "a").await, StepState::TimedOut);
    assert_eq!(state(db, &id, "b").await, StepState::Running);
    assert!(is_not_held(&db.renew(&claim, minute(51)).await));
    finish(db, &id).await;
}

/// `a` renews and takes too long. `b` does not renew either: nobody knows whether
/// it still ran when its time was over.
async fn the_sweep_ends_what_is_overdue(db: &Database, project: &str, here: &str) {
    let id = start(db, project).await;
    let limit = (at(1), Some(TimeDelta::seconds(50)));
    for step in ["a", "b"] {
        let claim = lease(db, &id, step, here, 0).await.claim;
        db.started(&claim, &graph::stored, limit).await.unwrap();
        if step == "a" {
            db.renew(&claim, minute(30)).await.unwrap();
        }
    }
    let none: [&str; 0] = [];
    let mut sweep = Sweep::default();
    assert_eq!(sweep.run(db, &graph::stored, at(70)).await, none);
    assert_eq!(state(db, &id, "a").await, StepState::TimedOut);
    assert_eq!(state(db, &id, "b").await, StepState::Interrupted);
    finish(db, &id).await;
}

/// Runtime was off for a day. What was due is ended once, and a problem is said
/// once, not on every look.
async fn a_day_later_all_is_ended_once(db: &Database, project: &str, here: &str) {
    const DAY: i64 = 24 * 60 * 60;
    let (id, broken) = (start(db, project).await, start(db, project).await);
    begun(db, &id, "a", "far").await;
    lease(db, &id, "b", "far", 0).await;
    begun(db, &broken, "a", here).await;
    let graph = get(db, &broken).await.graph;
    set_graph(db, &broken, "{}").await;
    let mut sweep = Sweep::default();
    let problems = sweep.run(db, &graph::stored, at(DAY)).await;
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains(&broken));
    let once = get(db, &id).await;
    assert_eq!(state(db, &id, "a").await, StepState::Interrupted);
    assert_eq!(state(db, &id, "b").await, StepState::Queued);
    let none: [&str; 0] = [];
    assert_eq!(sweep.run(db, &graph::stored, at(DAY + 1)).await, none);
    assert_eq!(get(db, &id).await, once);
    set_graph(db, &broken, &graph).await;
    finish(db, &broken).await;
    finish(db, &id).await;
}

/// What both databases have to do.
async fn keeps_leases(place: Place) {
    let db = Box::pin(place.open(&[])).await.unwrap();
    let project = project(&db, "acme/app").await;
    let here = db.embedded_host().await.unwrap();
    assert_eq!(db.embedded_host().await.unwrap(), here);
    remote(&db).await;
    an_old_result_changes_nothing(&db, &project, &here).await;
    a_result_after_another_host_took_over(&db, &project, &here).await;
    a_made_up_lease_leaves_nothing(&db, &project, &here).await;
    a_broken_execution_is_named(&db, &project, &here).await;
    a_result_counts_once(&db, &project, &here).await;
    two_renewals_at_once_give_one_lease(&db, &project, &here).await;
    a_lease_that_ended_stays_so(&db, &project, &here).await;
    a_lost_host_loses_only_its_own(&db, &project, &here).await;
    a_cancelled_step_keeps_its_lease(&db, &project, &here).await;
    a_step_that_is_out_of_time_has_no_lease(&db, &project, &here).await;
    a_step_that_takes_too_long_times_out(&db, &project, &here).await;
    the_sweep_ends_what_is_overdue(&db, &project, &here).await;
    a_day_later_all_is_ended_once(&db, &project, &here).await;
    a_renewal_and_an_end_do_not_mix(&db, &project, &here).await;
    Projects::delete(&db, &project, 1).await.unwrap();
}

#[tokio::test]
async fn sqlite_keeps_leases() {
    keeps_leases(Place::sqlite()).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_leases() {
    keeps_leases(Place::postgres("leases").await).await;
}
