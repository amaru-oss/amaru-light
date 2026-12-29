use super::*;
use amaru_workflow::builtin;
use chrono::TimeDelta;
use std::collections::BTreeMap;

const GIB: u64 = 1024 * 1024 * 1024;

const ALL: Room = Room {
    steps: 4,
    cpu_millis: 8000,
    memory_bytes: 16 * GIB,
};

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + TimeDelta::minutes(minutes)
}

const fn need(cpu_millis: u32, gib: u64) -> Room {
    Room {
        steps: 1,
        cpu_millis,
        memory_bytes: gib * GIB,
    }
}

/// `left` is `None` for work that did not begin.
fn ready(id: u32, left: Option<usize>, since: i64) -> Ready<u32> {
    Ready {
        id,
        need: need(1000, 1),
        has_begun: left.is_some(),
        left: left.unwrap_or(9),
        since: at(since),
        hold: None,
    }
}

fn one_at_a_time(ready: Vec<Ready<u32>>) -> Vec<u32> {
    let one = Room { steps: 1, ..ALL };
    choose(one, one, ready).start
}

/// A ticket that was at `steps` of a workflow, and is ready at the last.
fn at_step_of(graph: &Graph, id: u32, steps: &[&str], since: i64) -> Ready<u32> {
    assert!(steps.iter().all(|step| graph.node(step).is_some()));
    let (now, before) = steps.split_last().unwrap();
    let left = nearest(graph, now, before.iter().copied());
    ready(id, Some(left), since)
}

fn at_step(id: u32, steps: &[&str], since: i64) -> Ready<u32> {
    at_step_of(&builtin::default_graph(), id, steps, since)
}

#[test]
fn a_review_round_goes_before_a_new_ticket() {
    const PUBLISHED: [&str; 6] = [
        "plan",
        "implement",
        "run_checks",
        "self_review",
        "publish",
        "await_review",
    ];
    // The first two came equally near, so the older one goes first. All others waited
    // longer, and this does not help them (#462).
    let round = [&PUBLISHED[..], &["address_review"]].concat();
    let order = [
        at_step(1, &round, 90),
        at_step(2, &[&round[..], &["run_checks"]].concat(), 91),
        at_step(3, &PUBLISHED[..5], 80),
        at_step(4, &PUBLISHED[..4], 70),
        at_step(5, &PUBLISHED[..3], 60),
        at_step(6, &PUBLISHED[..2], 50),
        ready(7, None, 0),
    ];
    for first in 0..order.len() {
        let rest = order[first..].iter().rev().cloned().collect();
        assert_eq!(one_at_a_time(rest), [order[first].id]);
    }
}

#[test]
fn an_early_end_that_was_missed_does_not_count() {
    let (backport, fix) = (builtin::backport_graph(), builtin::fix_build_graph());
    let publish = ["plan", "implement", "run_checks", "self_review", "publish"];
    let publish = at_step(1, &publish, 90);
    for late in [
        at_step_of(&backport, 2, &["cherry_pick", "picked", "adapt"], 0),
        at_step_of(&fix, 2, &["retry_build", "implement"], 0),
        // It can fail, and the way from there to a good end is short.
        at_step_of(&fix, 2, &["implement"], 0),
        at_step_of(&fix, 2, &["implement", "run_checks"], 0),
    ] {
        assert_eq!(one_at_a_time(vec![late, publish.clone()]), [1]);
    }
    assert_eq!(steps_left(&fix, "report_build"), 1);
}

#[test]
fn new_work_starts_in_the_order_it_came() {
    let mut long = ready(1, None, 0);
    long.left = 30;
    assert_eq!(one_at_a_time(vec![ready(2, None, 1), long]), [1]);
}

#[test]
fn a_big_step_is_not_passed_by_small_ones() {
    let mut big = ready(1, Some(1), 5);
    big.need = need(1000, 12);
    let free = Room {
        memory_bytes: 6 * GIB,
        ..ALL
    };
    let choice = choose(
        ALL,
        free,
        vec![ready(2, Some(2), 0), big, ready(3, None, 0)],
    );
    assert!(choice.start.is_empty());
    let (need, free) = (12 * GIB, 6 * GIB);
    let part = Part::Memory;
    let next = Wait::Next { part, need, free };
    let wait = [(1, next), (2, Wait::Behind(1)), (3, Wait::Behind(2))];
    assert_eq!(choice.wait, wait);
}

#[test]
fn the_reason_never_says_that_there_is_as_much_as_it_needs() {
    let (part, need, free) = (Part::Memory, GIB, GIB - 1);
    let text = Wait::Next { part, need, free }.to_string();
    let ends = "needs 1024 MiB of memory, and 1023 MiB of memory is free.";
    assert!(text.ends_with(ends), "{text}");
}

#[test]
fn the_reason_is_the_part_that_a_small_step_does_not_free() {
    let free = Room {
        steps: 0,
        memory_bytes: 0,
        ..ALL
    };
    let choice = choose(ALL, free, vec![ready(1, None, 0)]);
    let (part, need, free) = (Part::Memory, GIB, 0);
    assert_eq!(choice.wait, [(1, Wait::Next { part, need, free })]);
}

#[test]
fn what_cannot_start_is_in_nobodys_way() {
    let mut huge = ready(1, Some(1), 0);
    huge.need = need(9000, 1);
    let mut signed_out = ready(2, Some(1), 0);
    let hold = Hold::SignedOut {
        account: "Work".into(),
    };
    signed_out.hold = Some(hold.clone());
    let choice = choose(ALL, ALL, vec![huge, signed_out, ready(3, None, 0)]);
    assert_eq!(choice.start, [3]);
    let (need, all) = (9000, 8000);
    let part = Part::Cpu;
    let wait = [(1, Wait::TooBig { part, need, all }), (2, Wait::Held(hold))];
    assert_eq!(choice.wait, wait);
}

#[test]
fn the_reason_names_what_is_missing() {
    let limit = |until| {
        let account = "Work".into();
        Wait::Held(Hold::UsageLimit { account, until })
    };
    let next = |part, need, free| Wait::Next { part, need, free };
    let (part, need, all) = (Part::Cpu, 9500, 8000);
    for (wait, text) in [
        (
            limit(Some(at(90))),
            "The account Work has no usage left until 1970-01-01 01:30 UTC.",
        ),
        (limit(None), "The account Work has no usage left."),
        (
            Wait::TooBig { part, need, all },
            "It needs 9.500 processors, and this Host has 8.000 processors in all.",
        ),
        (
            next(Part::Memory, 2 * GIB, GIB),
            "It is next. It needs 2048 MiB of memory, and 1024 MiB of memory is free.",
        ),
        (
            next(Part::Steps, 1, 0),
            "It is next, and waits for a running Step to end.",
        ),
        (Wait::Behind(1), "One Step goes before it."),
        (Wait::Behind(3), "3 Steps go before it."),
    ] {
        assert_eq!(wait.to_string(), text);
    }
}

#[test]
fn the_way_to_the_end_is_the_shortest_one() {
    let graph = builtin::default_graph();
    let left = |step: &str| steps_left(&graph, step);
    let start = left(&graph.start);
    for edge in &graph.edges {
        assert!(left(&edge.from) <= left(&edge.to) + 1, "{}", edge.id);
    }
    assert!(graph.nodes.iter().any(|node| left(&node.id) == 0));
    assert!((2..graph.nodes.len()).contains(&start));
    assert_eq!(left("no such Step"), graph.nodes.len());
}

#[test]
fn an_end_that_is_not_good_is_not_done() {
    let mut graph = builtin::default_graph();
    for node in &mut graph.nodes {
        if let NodeKind::Terminal(end) = &mut node.kind {
            end.result = TerminalResult::Failure;
        }
    }
    assert_eq!(steps_left(&graph, &graph.start), graph.nodes.len());
}

/// A ticket of the simulation: implement, checks, review by an agent, publish.
/// Then a person reviews it, and up to three times sends it back.
struct Ticket {
    left: usize,
    /// The least that `left` was.
    nearest: usize,
    rounds: u32,
    has_begun: bool,
    since: i64,
    need: Room,
}

/// Numbers that look random and are the same in each run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        u32::try_from((self.0 >> 33) % u64::from(sides)).unwrap()
    }

    fn need(&mut self) -> Room {
        need(500 + 500 * self.roll(16), 1 + u64::from(self.roll(16)))
    }
}

struct Simulation {
    now: i64,
    dice: Dice,
    waiting: BTreeMap<u32, Ticket>,
    /// By when it ends, and its id.
    running: BTreeMap<(i64, u32), Ticket>,
    /// With a person, by when they answer, and its id.
    away: BTreeMap<(i64, u32), Ticket>,
    /// The longest that work which began waited for room.
    longest: i64,
    /// When each one was done, in order.
    done: Vec<i64>,
}

impl Simulation {
    fn new(tickets: u32) -> Self {
        let mut dice = Dice(7);
        let ticket = |id| {
            let new = Ticket {
                left: 5,
                nearest: 5,
                rounds: 0,
                has_begun: false,
                since: 0,
                need: dice.need(),
            };
            (id, new)
        };
        let waiting = (0..tickets).map(ticket).collect();
        Self {
            now: 0,
            dice,
            waiting,
            running: BTreeMap::new(),
            away: BTreeMap::new(),
            longest: 0,
            done: Vec::new(),
        }
    }

    fn start(&mut self) {
        let ready = self.waiting.iter().map(|(id, one)| Ready {
            id: *id,
            need: one.need,
            has_begun: one.has_begun,
            left: one.nearest,
            since: at(one.since),
            hold: None,
        });
        let ready = ready.collect();
        let used = |free: Room, one: &Ticket| free.without(one.need);
        let free = self.running.values().fold(ALL, used);
        for id in choose(ALL, free, ready).start {
            let mut one = self.waiting.remove(&id).unwrap();
            if one.has_begun {
                self.longest = self.longest.max(self.now - one.since);
            }
            one.has_begun = true;
            let end = self.now + 1 + i64::from(self.dice.roll(60));
            self.running.insert((end, id), one);
        }
        let memory: u64 = self.running.values().map(|one| one.need.memory_bytes).sum();
        let cpu: u32 = self.running.values().map(|one| one.need.cpu_millis).sum();
        assert!(memory <= ALL.memory_bytes && cpu <= ALL.cpu_millis);
        assert!(self.running.len() <= 4);
    }

    /// Go on to when the next Step ends or the next person answers.
    fn go_on(&mut self) {
        let answer = self.away.first_key_value().map(|(key, _)| *key);
        let end = self.running.first_key_value().map(|(key, _)| *key);
        if end.is_none() || answer.is_some_and(|answer| Some(answer) < end) {
            let ((now, id), one) = self.away.pop_first().unwrap();
            return self.answered(now, id, one);
        }
        let ((now, id), mut one) = self.running.pop_first().unwrap();
        self.now = now;
        one.left -= 1;
        one.nearest = one.nearest.min(one.left);
        if one.left == 1 {
            let answer = now + i64::from(self.dice.roll(24 * 60));
            self.away.insert((answer, id), one);
        } else {
            self.wait(id, one);
        }
    }

    fn answered(&mut self, now: i64, id: u32, mut one: Ticket) {
        self.now = now;
        if one.rounds == 3 || self.dice.roll(2) == 0 {
            self.done.push(now);
            return;
        }
        (one.left, one.rounds) = (5, one.rounds + 1);
        self.wait(id, one);
    }

    fn wait(&mut self, id: u32, mut one: Ticket) {
        (one.since, one.need) = (self.now, self.dice.need());
        self.waiting.insert(id, one);
    }
}

#[test]
fn a_thousand_tickets_all_end() {
    let mut all = Simulation::new(1000);
    while all.done.len() < 1000 {
        all.start();
        all.go_on();
    }
    assert!(all.waiting.is_empty() && all.running.is_empty() && all.away.is_empty());
    // Work comes back from people all the time and can go first, but not for ever: of
    // the 143 days that this takes, no Step that began waits for more than two.
    assert!(all.longest < 2 * 24 * 60, "{} minutes", all.longest);
}
