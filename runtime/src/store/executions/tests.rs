mod leases;

use super::*;
use crate::{
    domain::{Command, NotNow, Project, Projects, Signal},
    graph,
    store::{
        database::tests::Place,
        projects::{HAS_WORK, tests::plain},
    },
};
use amaru_workflow::{
    model::Graph,
    plan::{Outcome, OutcomeKind},
};

/// Two branches that run at once, as the contract writes a graph.
const PARALLEL: &str = r#"{
    "schemaVersion": 1, "start": "fork",
    "nodes": [
        {"id": "fork", "name": "Fork", "kind": "fork"},
        {"id": "a", "name": "A", "kind": "agent", "contract": {"objective": "Do a"}},
        {"id": "b", "name": "B", "kind": "agent", "contract": {"objective": "Do b"}},
        {"id": "join", "name": "Join", "kind": "join", "policy": "all"},
        {"id": "done", "name": "Done", "kind": "terminal", "result": "success"}
    ],
    "edges": [
        {"id": "1", "from": "fork", "to": "a", "on": "completed"},
        {"id": "2", "from": "fork", "to": "b", "on": "completed"},
        {"id": "3", "from": "a", "to": "join", "on": "completed"},
        {"id": "4", "from": "b", "to": "join", "on": "completed"},
        {"id": "5", "from": "join", "to": "done", "on": "completed"}
    ]
}"#;

async fn project(db: &Database, repository: &str) -> String {
    let command = Command {
        operation: "createProject",
        key: repository.into(),
        digest: [0; 32],
    };
    let answer = |project: Project| Ok(project.id);
    let made = Projects::create(db, command, repository, plain("{}"), &answer);
    made.await.unwrap()
}

async fn start(db: &Database, project: &str) -> String {
    let with = Pinned {
        project,
        ticket: "t1",
        workflow: "w",
        version: 3,
        graph: PARALLEL,
        graph_digest: "sha256:0",
        published_at: DateTime::UNIX_EPOCH,
        settings: "{}",
        settings_digest: "0",
    };
    Executions::start(db, with, &graph::stored).await.unwrap()
}

async fn get(db: &Database, id: &str) -> Kept {
    Executions::get(db, id).await.unwrap()
}

/// Say `signal` about the attempt at `step`.
async fn say(db: &Database, id: &str, step: &str, signal: Signal) -> Result<Kept, Refusal> {
    let change = |graph: &Graph, it: &mut Execution| {
        let one = it.attempts.iter().find(|one| one.step == step).unwrap();
        let taken = it.take(graph, one.number, signal.clone());
        taken.map_err(|_| Refusal::Conflict("not now"))
    };
    Executions::change(db, id, &graph::stored, &change).await
}

/// The same, and what it returns is what a later start reads.
async fn say_and_read(db: &Database, id: &str, step: &str, signal: Signal) -> Kept {
    let kept = say(db, id, step, signal).await.unwrap();
    assert_eq!(kept, get(db, id).await);
    kept
}

async fn run(db: &Database, id: &str, step: &str) -> Kept {
    say_and_read(db, id, step, Signal::Lease).await;
    say_and_read(db, id, step, Signal::Begin).await
}

fn end(kind: OutcomeKind) -> Signal {
    Signal::End(Box::new(Outcome::of(kind)))
}

async fn two_steps_run_at_once(db: &Database, id: &str) {
    let first = get(db, id).await;
    assert_eq!((first.header.version, first.graph.as_str()), (3, PARALLEL));
    assert_eq!(first.execution.state, ExecutionState::Queued);
    assert_eq!(
        (first.header.span, first.header.revision),
        (Span::default(), 1)
    );
    let one = run(db, id, "a").await;
    let both = run(db, id, "b").await;
    assert!(one.header.span.started_at.is_some());
    assert_eq!(
        (both.header.span, both.spans[1]),
        (one.header.span, one.spans[1])
    );
    assert!(both.spans[2].started_at >= both.spans[1].started_at);
    let running = both.execution.attempts.iter();
    let running = running.filter(|one| one.state == StepState::Running);
    assert_eq!(running.count(), 2);
    assert!(both.header.span.ended_at.is_none());
    assert_eq!(both.header.revision, 5);
}

/// Both reach the join. Were one lost, it would wait for ever.
async fn two_ends_at_once_both_count(db: &Database, id: &str) {
    let (one, two) = tokio::join!(
        say(db, id, "a", end(OutcomeKind::Completed)),
        say(db, id, "b", end(OutcomeKind::Completed))
    );
    let kept = get(db, id).await;
    let last = [one.unwrap(), two.unwrap()].into_iter();
    assert_eq!(last.max_by_key(|one| one.header.revision).unwrap(), kept);
    assert_eq!(kept.execution.state, ExecutionState::Succeeded);
    assert!(kept.header.span.ended_at.is_some());
    let steps: Vec<&str> = kept
        .execution
        .attempts
        .iter()
        .map(|one| &*one.step)
        .collect();
    assert_eq!(steps, ["fork", "a", "b", "join", "done"]);
}

async fn a_refused_change_leaves_nothing(db: &Database, id: &str) {
    let before = get(db, id).await;
    let again = say(db, id, "a", end(OutcomeKind::Failed)).await;
    assert!(matches!(again, Err(Refusal::Conflict(_))));
    let half = |_: &Graph, it: &mut Execution| {
        it.attempts.clear();
        Err(Refusal::Conflict("half way"))
    };
    let half = Executions::change(db, id, &graph::stored, &half).await;
    assert!(half.is_err());
    assert_eq!(get(db, id).await, before);
    let nobody = say(db, "nobody", "a", Signal::Lease).await;
    assert!(matches!(nobody, Err(Refusal::NotFound)));
}

async fn cancel(db: &Database, id: &str) -> Kept {
    let cancel = |_: &Graph, it: &mut Execution| {
        let done = it.cancel();
        done.map_err(|e: NotNow| Refusal::Failed(format!("{e:?}").into()))
    };
    let kept = Executions::change(db, id, &graph::stored, &cancel).await;
    kept.unwrap()
}

/// Out of time is an end that a later start knows. One that went back to wait
/// has none.
async fn the_times_follow_the_state(db: &Database, project: &str) {
    let id = start(db, project).await;
    run(db, &id, "a").await;
    let out = say_and_read(db, &id, "a", Signal::TimeOut).await;
    assert!(out.spans[1].ended_at.is_some());
    let back = say_and_read(db, &id, "a", Signal::Resume).await;
    assert_eq!(back.spans[1], Span::default());
    cancel(db, &id).await;
}

async fn a_project_with_work_stays(db: &Database, project: &str) {
    let id = start(db, project).await;
    run(db, &id, "a").await;
    run(db, &id, "b").await;
    let kept = say_and_read(db, &id, "b", end(OutcomeKind::Blocked)).await;
    assert!(kept.execution.attempts[2].stuck);
    let refused = Projects::delete(db, project, 1).await;
    assert!(matches!(refused, Err(Refusal::Conflict(HAS_WORK))));
    let kept = cancel(db, &id).await;
    assert_eq!(kept, get(db, &id).await);
    assert!(kept.execution.attempts[1].stopping);
    let kept = say_and_read(db, &id, "a", end(OutcomeKind::Failed)).await;
    assert_eq!(kept.execution.state, ExecutionState::Cancelled);
    Projects::delete(db, project, 1).await.unwrap();
    let gone = Executions::get(db, &id).await;
    assert!(matches!(gone, Err(Refusal::NotFound)));
}

/// What both databases have to do.
async fn keeps_executions(place: Place) {
    let db = Box::pin(place.open(&[])).await.unwrap();
    let project = project(&db, "acme/app").await;
    let id = start(&db, &project).await;
    two_steps_run_at_once(&db, &id).await;
    two_ends_at_once_both_count(&db, &id).await;
    a_refused_change_leaves_nothing(&db, &id).await;
    the_times_follow_the_state(&db, &project).await;
    a_project_with_work_stays(&db, &project).await;
}

#[tokio::test]
async fn sqlite_keeps_executions() {
    keeps_executions(Place::sqlite()).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_executions() {
    keeps_executions(Place::postgres("executions").await).await;
}
