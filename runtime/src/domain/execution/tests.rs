use super::{ExecutionState as E, StepState as S, *};
use amaru_workflow::builtin;
use serde_json::{Value, json};

fn agent(id: &str, attempts: u32) -> Value {
    json!({
        "id": id, "name": id, "kind": "agent", "max_attempts": attempts,
        "contract": { "objective": "Do it" }
    })
}

fn other(id: &str, kind: &str, more: &Value) -> Value {
    let mut node = json!({ "id": id, "name": id, "kind": kind });
    for (key, value) in more.as_object().unwrap() {
        node[key] = value.clone();
    }
    node
}

/// `edges` are `from to`, or `from to on`.
fn graph(start: &str, nodes: &[Value], edges: &[&str]) -> Graph {
    let edge = |(number, words): (usize, &&str)| {
        let words: Vec<&str> = words.split(' ').collect();
        let on = words.get(2).unwrap_or(&"completed");
        json!({ "id": format!("e{number}"), "from": words[0], "to": words[1], "on": on })
    };
    let edges: Vec<Value> = edges.iter().enumerate().map(edge).collect();
    serde_json::from_value(json!({ "start": start, "nodes": nodes, "edges": edges })).unwrap()
}

fn done() -> Value {
    other("done", "terminal", &json!({ "result": "success" }))
}

fn line() -> Graph {
    graph("a", &[agent("a", 1), done()], &["a done"])
}

/// Two branches that run at once.
fn parallel(policy: &str) -> Graph {
    let nodes = [
        other("fork", "fork", &json!({})),
        agent("a", 1),
        agent("b", 1),
        other("join", "join", &json!({ "policy": policy })),
        done(),
    ];
    let edges = ["fork a", "fork b", "a join", "b join", "join done"];
    graph("fork", &nodes, &edges)
}

/// The first of two branches wins, and there is work after that.
fn race() -> Graph {
    let mut nodes = vec![other("fork", "fork", &json!({})), agent("last", 1), done()];
    nodes.extend(["a", "b"].map(|id| agent(id, 1)));
    nodes.push(other("join", "join", &json!({ "policy": "any" })));
    let edges = [
        "fork a",
        "fork b",
        "a join",
        "b join",
        "join last",
        "last done",
    ];
    graph("fork", &nodes, &edges)
}

/// A person first, a loop, and two tries.
fn asks() -> Graph {
    let nodes = [
        other("ask", "human", &json!({ "request": "approval" })),
        agent("work", 2),
        agent("fix", 1),
        done(),
    ];
    graph(
        "ask",
        &nodes,
        &["ask work", "work done", "work fix failed", "fix work"],
    )
}

fn of(kind: OutcomeKind) -> Signal {
    Signal::End(Box::new(Outcome::of(kind)))
}

/// The number of the last attempt at `step`.
fn last(it: &Execution, step: &str) -> i64 {
    let mut found = it.attempts.iter().rev();
    found.find(|one| one.step == step).unwrap().number
}

fn state(it: &Execution, step: &str) -> S {
    it.attempts[usize::try_from(last(it, step)).unwrap() - 1].state
}

fn run(it: &mut Execution, graph: &Graph, step: &str) {
    let number = last(it, step);
    it.take(graph, number, Signal::Lease).unwrap();
    it.take(graph, number, Signal::Begin).unwrap();
}

fn ends(it: &mut Execution, graph: &Graph, step: &str, kind: OutcomeKind) {
    run(it, graph, step);
    it.take(graph, last(it, step), of(kind)).unwrap();
}

#[test]
fn a_line_runs_to_its_end() {
    let graph = line();
    let mut it = Execution::start(&graph).unwrap();
    assert_eq!((it.state, state(&it, "a")), (E::Queued, S::Queued));
    run(&mut it, &graph, "a");
    assert_eq!(it.state, E::Running);
    it.take(&graph, 1, of(OutcomeKind::Completed)).unwrap();
    assert_eq!(it.state, E::Succeeded);
}

#[test]
fn a_graph_without_work_is_over_at_once() {
    let it = Execution::start(&graph("done", &[done()], &[])).unwrap();
    assert_eq!(it.state, E::Succeeded);
}

#[test]
fn two_branches_run_at_the_same_time() {
    let graph = parallel("all");
    let mut it = Execution::start(&graph).unwrap();
    run(&mut it, &graph, "a");
    run(&mut it, &graph, "b");
    assert_eq!((state(&it, "a"), state(&it, "b")), (S::Running, S::Running));
    it.take(&graph, last(&it, "a"), of(OutcomeKind::Completed))
        .unwrap();
    assert_eq!((it.state, state(&it, "join")), (E::Running, S::Pending));
    it.take(&graph, last(&it, "b"), of(OutcomeKind::Completed))
        .unwrap();
    assert_eq!(it.state, E::Succeeded);
}

/// The branch that is not needed is told to stop, and is waited for.
#[test]
fn an_execution_is_over_when_nothing_runs_any_more() {
    let graph = parallel("any");
    let mut it = Execution::start(&graph).unwrap();
    run(&mut it, &graph, "b");
    ends(&mut it, &graph, "a", OutcomeKind::Completed);
    assert_eq!((it.state, state(&it, "b")), (E::Running, S::Running));
    let b = last(&it, "b");
    assert!(it.attempts[usize::try_from(b).unwrap() - 1].stopping);
    it.take(&graph, b, of(OutcomeKind::Completed)).unwrap();
    assert_eq!((it.state, state(&it, "b")), (E::Succeeded, S::Succeeded));
}

#[test]
fn a_failed_step_is_tried_again_and_then_takes_its_edge() {
    let graph = asks();
    let mut it = Execution::start(&graph).unwrap();
    assert_eq!(
        (it.state, state(&it, "ask")),
        (E::Waiting, S::AwaitingApproval)
    );
    it.take(&graph, 1, of(OutcomeKind::Completed)).unwrap();
    ends(&mut it, &graph, "work", OutcomeKind::Failed);
    assert_eq!(it.attempts.last().unwrap().attempt, 2);
    ends(&mut it, &graph, "work", OutcomeKind::Failed);
    assert_eq!(state(&it, "fix"), S::Queued);
}

/// A condition reads how the Step right before it ended, also when it failed.
#[test]
fn a_condition_sees_the_step_that_just_ended() {
    let nodes = [
        agent("a", 1),
        other("if", "condition", &json!({})),
        agent("b", 1),
        done(),
    ];
    let mut graph = graph(
        "a",
        &nodes,
        &["a if", "a if failed", "if b", "if done", "b done"],
    );
    graph.edges[2].cel = Some("a.outcome == 'failed'".into());
    for (kind, next) in [(OutcomeKind::Failed, "b"), (OutcomeKind::Completed, "done")] {
        let mut it = Execution::start(&graph).unwrap();
        ends(&mut it, &graph, "a", kind);
        assert_eq!(it.attempts.last().unwrap().step, next);
    }
}

#[test]
fn a_stuck_step_waits_for_a_person() {
    for kind in [
        OutcomeKind::Failed,
        OutcomeKind::Blocked,
        OutcomeKind::NeedsInput,
        OutcomeKind::Cancelled,
    ] {
        let graph = line();
        let mut it = Execution::start(&graph).unwrap();
        ends(&mut it, &graph, "a", kind);
        assert_eq!(it.state, E::Waiting, "{kind:?}");
        it.take(&graph, 1, Signal::Retry).unwrap();
        // Not twice.
        assert!(it.clone().take(&graph, 1, Signal::Retry).is_err());
        assert_eq!((it.state, it.attempts[1].attempt), (E::Running, 2));
        ends(&mut it, &graph, "a", OutcomeKind::Completed);
        assert_eq!(it.state, E::Succeeded);
    }
}

/// The join went on without it, so what comes after must not run twice.
#[test]
fn a_stuck_step_of_a_branch_that_is_not_needed_stays_over() {
    let graph = race();
    let mut it = Execution::start(&graph).unwrap();
    ends(&mut it, &graph, "a", OutcomeKind::Blocked);
    assert!(it.attempts.iter().any(|one| one.step == "a" && one.stuck));
    ends(&mut it, &graph, "b", OutcomeKind::Completed);
    assert_eq!(state(&it, "last"), S::Queued);
    let number = last(&it, "a");
    let again = it.clone().take(&graph, number, Signal::Retry);
    assert_eq!(again, Err(NotNow::State(S::Failed)));
    assert_eq!(it.retry_step("a"), Err(NotNow::State(S::Failed)));
}

/// It did not do its work, so it is not shown as if it did.
#[test]
fn a_step_that_was_told_to_stop_can_end_without_success() {
    let graph = line();
    for kind in [OutcomeKind::Blocked, OutcomeKind::NeedsInput] {
        let mut it = Execution::start(&graph).unwrap();
        run(&mut it, &graph, &graph.start);
        it.cancel().unwrap();
        let number = last(&it, &graph.start);
        it.take(&graph, number, of(kind)).unwrap();
        assert_eq!(state(&it, &graph.start), S::Failed);
        assert_eq!(it.state, E::Cancelled);
    }
}

/// It can have had effects, so it is never started again on its own. Going on
/// does not use up an attempt.
#[test]
fn an_attempt_that_was_cut_off_waits_for_a_person() {
    for (signal, cut) in [
        (Signal::Interrupt, S::Interrupted),
        (Signal::TimeOut, S::TimedOut),
    ] {
        let graph = line();
        let mut it = Execution::start(&graph).unwrap();
        run(&mut it, &graph, "a");
        it.take(&graph, 1, signal).unwrap();
        assert_eq!((it.state, state(&it, "a")), (E::Waiting, cut));
        let mut resumed = it.clone();
        resumed.take(&graph, 1, Signal::Resume).unwrap();
        assert_eq!(
            (resumed.attempts.len(), resumed.attempts[0].attempt),
            (1, 1)
        );
        assert_eq!(resumed.state, E::Running);
        it.take(&graph, 1, Signal::Abandon).unwrap();
        assert_eq!((it.state, state(&it, "a")), (E::Waiting, S::Cancelled));
    }
}

#[test]
fn a_person_can_cancel_in_every_state() {
    let graph = line();
    let start = || Execution::start(&graph).unwrap();
    let after = |signals: &[Signal]| {
        let mut it = start();
        for signal in signals {
            it.take(&graph, 1, signal.clone()).unwrap();
        }
        it.cancel().unwrap();
        (it.state, it.attempts[0].state)
    };
    let (lease, begin) = (Signal::Lease, Signal::Begin);
    assert_eq!(after(&[]), (E::Cancelled, S::Cancelled));
    assert_eq!(after(std::slice::from_ref(&lease)), (E::Running, S::Leased));
    assert_eq!(
        after(&[lease.clone(), begin.clone()]),
        (E::Running, S::Running)
    );
    let cut = [lease.clone(), begin.clone(), Signal::Interrupt];
    assert_eq!(after(&cut), (E::Cancelled, S::Cancelled));
    let stuck = [lease, begin, of(OutcomeKind::Failed)];
    assert_eq!(after(&stuck), (E::Cancelled, S::Failed));
}

/// The graph ended it well, and a person cancels while a branch still stops.
#[test]
fn a_person_overrides_how_the_graph_ends() {
    let graph = parallel("any");
    let mut it = Execution::start(&graph).unwrap();
    run(&mut it, &graph, "b");
    ends(&mut it, &graph, "a", OutcomeKind::Completed);
    it.cancel().unwrap();
    it.take(&graph, last(&it, "b"), of(OutcomeKind::Completed))
        .unwrap();
    assert_eq!(it.state, E::Cancelled);
}

/// The running Step can end well, and the Execution is cancelled all the same.
#[test]
fn a_cancelled_execution_ends_with_its_running_step() {
    let graph = line();
    let mut it = Execution::start(&graph).unwrap();
    run(&mut it, &graph, "a");
    it.cancel().unwrap();
    it.cancel().unwrap();
    it.take(&graph, 1, of(OutcomeKind::Completed)).unwrap();
    assert_eq!((it.state, state(&it, "a")), (E::Cancelled, S::Succeeded));
    assert_eq!(it.cancel(), Err(NotNow::Ending));
}

/// Written out, so that a change of the table is a change here.
const ALLOWED: [(S, &[S]); 12] = [
    (
        S::Pending,
        &[
            S::Skipped,
            S::Refused,
            S::AwaitingApproval,
            S::Queued,
            S::Succeeded,
            S::Cancelled,
        ],
    ),
    (S::Skipped, &[]),
    (S::Refused, &[]),
    (
        S::AwaitingApproval,
        &[S::Queued, S::Succeeded, S::Failed, S::Cancelled],
    ),
    (S::Queued, &[S::Leased, S::Succeeded, S::Cancelled]),
    (S::Leased, &[S::Queued, S::Running, S::Cancelled]),
    (
        S::Running,
        &[
            S::Queued,
            S::Succeeded,
            S::Failed,
            S::TimedOut,
            S::Interrupted,
            S::Cancelled,
        ],
    ),
    (S::Succeeded, &[]),
    (S::Failed, &[]),
    (S::TimedOut, &[S::Queued, S::Cancelled]),
    (S::Interrupted, &[S::Queued, S::Cancelled]),
    (S::Cancelled, &[]),
];

#[test]
fn only_these_changes_are_allowed() {
    for (from, to) in ALLOWED {
        for (next, _) in ALLOWED {
            assert_eq!(
                from.may_become(next),
                to.contains(&next),
                "{from:?} to {next:?}"
            );
        }
    }
}

/// Numbers that look random, and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap()
    }

    fn signal(&mut self) -> Signal {
        let kinds = [
            OutcomeKind::Completed,
            OutcomeKind::Failed,
            OutcomeKind::Blocked,
            OutcomeKind::NeedsInput,
            OutcomeKind::Handover,
            OutcomeKind::Cancelled,
        ];
        match self.roll(16) {
            0..=2 => Signal::Lease,
            3..=5 => Signal::Begin,
            6..=8 => of(OutcomeKind::Completed),
            9 => of(kinds[self.roll(kinds.len())]),
            10 => Signal::Release,
            11 => Signal::TimeOut,
            12 => Signal::Interrupt,
            13 => Signal::Resume,
            14 => Signal::Abandon,
            _ => Signal::Retry,
        }
    }
}

/// What holds between two events, whatever happened.
fn check(before: &Execution, after: &Execution) {
    assert!(after.attempts.len() >= before.attempts.len());
    let (known, new) = after.attempts.split_at(before.attempts.len());
    for (old, now) in before.attempts.iter().zip(known) {
        check_attempt(old, now);
        // Nothing follows from what was told to stop.
        let follows = |one: &Attempt| one.follows == Some(old.number);
        assert!(!old.stopping || !new.iter().any(follows), "{old:?}");
    }
    assert!(
        before.ending.is_none() || new.is_empty(),
        "new work in an ending"
    );
    assert!(!before.state.is_over() || before == after);
    check_state(after);
}

fn check_attempt(old: &Attempt, now: &Attempt) {
    let same = |one: &Attempt| (one.number, one.step.clone(), one.visit, one.attempt);
    assert_eq!(same(old), same(now));
    let (_, allowed) = ALLOWED.iter().find(|(from, _)| *from == old.state).unwrap();
    assert!(old.state == now.state || allowed.contains(&now.state));
    // What was told to stop does not come back.
    let stops = now.state.is_over() || now.state.is_held();
    assert!(!old.stopping || stops, "{old:?} to {now:?}");
}

/// The state of the whole is that of its attempts.
fn check_state(it: &Execution) {
    let is = |state: fn(&Attempt) -> bool| it.attempts.iter().any(state);
    let is_held = is(|one| one.state.is_held());
    if it.state.is_over() {
        assert!(!is(|one| !one.state.is_over()), "{it:?}");
        return;
    }
    assert!(!is_held || it.state == E::Running);
    // There is always something that takes it further.
    let is_ready = is(|one| one.state == S::Queued);
    let person = is(|one| one.stuck || one.state.is_cut_off() || one.state == S::AwaitingApproval);
    assert!(is_held || is_ready || person, "{it:?}");
}

/// One Execution under random events, as it is after them.
fn play(graph: &Graph, dice: &mut Dice) -> Execution {
    let mut it = Execution::start(graph).unwrap();
    check(&it, &it);
    for _ in 0..500 {
        let mut next = it.clone();
        let done = if dice.roll(400) == 0 {
            next.cancel()
        } else {
            // Mostly one of the last, as the others are over.
            let all = it.attempts.len() + 1;
            let among = if dice.roll(4) == 0 { all } else { all.min(4) };
            let back = dice.roll(among);
            let number = i64::try_from(it.attempts.len() - back).unwrap();
            next.take(graph, number, dice.signal())
        };
        if done.is_ok() {
            check(&it, &next);
            it = next;
        }
    }
    it
}

#[test]
fn random_events_never_reach_a_forbidden_state() {
    let graphs = [
        line(),
        parallel("all"),
        parallel("any"),
        race(),
        asks(),
        builtin::default_graph(),
        builtin::adopt_graph(),
        builtin::analysis_graph(),
        builtin::review_graph(),
        builtin::backport_graph(),
    ];
    for (number, graph) in graphs.iter().enumerate() {
        let mut ends = Vec::new();
        for seed in 1..=300 {
            let seed = 0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed);
            let it = play(graph, &mut Dice(seed));
            // The first four have no loop, so nothing in them comes twice.
            let is_twice = it.attempts.iter().any(|one| one.visit > 1);
            assert!(number > 3 || !is_twice, "graph {number}: {it:?}");
            ends.push(it.state);
        }
        // It would prove little if none of them got to an end.
        assert!(ends.contains(&E::Succeeded), "graph {number}");
        assert!(ends.contains(&E::Cancelled), "graph {number}");
    }
}
