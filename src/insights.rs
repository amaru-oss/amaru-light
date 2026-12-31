//! What the bot finished in a period, how long it took, and how often it
//! needed a person: counted from the tickets' events, which are never changed.

use crate::{
    db::{History, Move},
    ticket::{Goal, State},
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::BTreeMap;

/// How many reasons for a stop are listed.
const REASONS: usize = 10;
/// How much of a reason is kept, in characters.
const REASON: usize = 200;

/// The time from `from` to before `to`.
#[derive(Clone, Copy, Debug)]
pub struct Period {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

impl Period {
    fn has(self, at: DateTime<Utc>) -> bool {
        self.from <= at && at < self.to
    }
}

/// Where the time of the merged tickets went, in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Spent {
    pub agent: i64,
    pub checks: i64,
    /// Blocked, or waiting for a review.
    pub person: i64,
    /// In the queue, or waiting for another ticket.
    pub other: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Passed {
    pub passed: usize,
    pub of: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Blocks {
    /// `None` for stops from before their reason was recorded.
    pub reason: Option<String>,
    pub count: usize,
}

/// What the tickets of a period say. Times are in seconds, one per ticket or
/// stop, so that whoever reads several bots can take a median over all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Work {
    /// Tickets whose own pull request was merged.
    pub merged: usize,
    /// Those that never stopped, and that nobody guided or tried again.
    pub unattended: usize,
    /// The tickets cancelled, by id.
    pub cancelled: Vec<i64>,
    /// How often a ticket stopped for a person.
    pub blocked: usize,
    pub blocks: Vec<Blocks>,
    /// How long each stop took that a person ended in the period.
    pub answers_secs: Vec<i64>,
    /// From the start of each merged ticket to its first pull request.
    pub pull_request_secs: Vec<i64>,
    /// From the start of each merged ticket to its merge.
    pub merged_secs: Vec<i64>,
    /// Merged tickets whose checks passed at the first try.
    pub checks_first_time: Passed,
    pub time_secs: Spent,
}

/// A move of a ticket with the state it leads to.
#[derive(Debug)]
struct Step<'a> {
    at: DateTime<Utc>,
    state: State,
    moved: &'a Move,
}

fn time(text: &str) -> Option<DateTime<Utc>> {
    let at = DateTime::parse_from_rfc3339(text).ok()?;
    Some(at.with_timezone(&Utc))
}

/// The state after `moved`. Some events leave out where a ticket goes: after
/// guidance or feedback it leaves the review, and unblocked it goes on from
/// the state that it stopped in.
fn after(moved: &Move, state: State, stopped: State) -> State {
    let named = |text: &Option<String>| text.as_deref().and_then(State::parse);
    if let Some(to) = named(&moved.to) {
        return to;
    }
    match (moved.kind.as_str(), named(&moved.from)) {
        ("UNBLOCKED", _) => stopped,
        ("STATE", Some(State::AwaitingReview)) => State::AddressingReview,
        ("STATE", Some(State::Waiting)) => State::Queued,
        _ => state,
    }
}

fn steps(history: &History) -> Vec<Step<'_>> {
    let (mut state, mut stopped) = (State::Queued, State::Queued);
    let mut steps = Vec::with_capacity(history.moves.len());
    for moved in &history.moves {
        let Some(at) = time(&moved.at) else { continue };
        let next = after(moved, state, stopped);
        if next == State::Blocked && state != State::Blocked {
            stopped = state;
        }
        state = next;
        steps.push(Step { at, state, moved });
    }
    steps
}

fn secs(from: DateTime<Utc>, to: DateTime<Utc>) -> i64 {
    (to - from).num_seconds().max(0)
}

impl Spent {
    const fn add(&mut self, state: State, secs: i64) {
        match state {
            State::Queued | State::Waiting => self.other += secs,
            State::Checking => self.checks += secs,
            State::Blocked | State::AwaitingReview => self.person += secs,
            State::Done | State::Cancelled => {}
            _ => self.agent += secs,
        }
    }
}

impl Work {
    /// Count the tickets that moved in `period`.
    pub fn count(histories: &[History], period: Period) -> Self {
        let mut work = Self::default();
        let mut reasons = BTreeMap::new();
        for history in histories {
            let steps = steps(history);
            work.add_stops(&steps, period, &mut reasons);
            if ended(&steps, State::Cancelled, period).is_some() {
                work.cancelled.push(history.ticket.id);
            }
            // An analysis or a review ends without a pull request of its own.
            let own = matches!(history.ticket.goal(), Goal::Implement | Goal::Backport);
            if let Some(end) = ended(&steps, State::Done, period).filter(|_| own) {
                work.add_merged(history, &steps[..=end]);
            }
        }
        work.blocks = most(reasons);
        work
    }

    fn add_stops(
        &mut self,
        steps: &[Step<'_>],
        period: Period,
        reasons: &mut BTreeMap<Option<String>, usize>,
    ) {
        let mut since = None;
        for step in steps {
            if step.state == State::Blocked {
                if since.is_none() {
                    since = Some(step.at);
                    if period.has(step.at) {
                        self.blocked += 1;
                        *reasons.entry(reason(step.moved)).or_default() += 1;
                    }
                }
            } else if let Some(since) = since.take()
                && step.moved.kind == "UNBLOCKED"
                && period.has(step.at)
            {
                self.answers_secs.push(secs(since, step.at));
            }
        }
    }

    /// Count a merged ticket; `steps` end with its merge.
    fn add_merged(&mut self, history: &History, steps: &[Step<'_>]) {
        let (Some(start), Some(end)) = (time(&history.created_at), steps.last()) else {
            return;
        };
        self.merged += 1;
        self.merged_secs.push(secs(start, end.at));
        let first = |state| steps.iter().find(|s| s.state == state);
        let has = |kind| steps.iter().any(|s| s.moved.kind == kind);
        if let Some(open) = first(State::AwaitingReview) {
            self.pull_request_secs.push(secs(start, open.at));
        }
        if first(State::Blocked).is_none() && !has("GUIDANCE") && !has("RETRIED") {
            self.unattended += 1;
        }
        if first(State::Checking).is_some() {
            self.checks_first_time.of += 1;
            self.checks_first_time.passed += usize::from(!has("CHECK_FAILED"));
        }
        let (mut state, mut since) = (State::Queued, start);
        for step in steps {
            self.time_secs.add(state, secs(since, step.at));
            (state, since) = (step.state, step.at);
        }
    }
}

/// The last step into `state` within `period`.
fn ended(steps: &[Step<'_>], state: State, period: Period) -> Option<usize> {
    steps
        .iter()
        .rposition(|s| s.state == state && s.moved.kind == "STATE" && period.has(s.at))
}

/// The first line of why a ticket stopped.
fn reason(moved: &Move) -> Option<String> {
    let line = moved.reason.as_deref()?.lines().next()?.trim();
    (!line.is_empty()).then(|| line.chars().take(REASON).collect())
}

/// The most frequent reasons.
fn most(reasons: BTreeMap<Option<String>, usize>) -> Vec<Blocks> {
    let mut blocks: Vec<_> = reasons
        .into_iter()
        .map(|(reason, count)| Blocks { reason, count })
        .collect();
    blocks.sort_by_key(|b| std::cmp::Reverse(b.count));
    blocks.truncate(REASONS);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ticket::{Origin, Ticket};

    /// A ticket created at 10:00 that moved at the given minutes past ten.
    fn history(moves: &[(i64, &str, &str, &str)]) -> History {
        let start = time("2026-12-21T10:00:00Z").unwrap();
        let text = |t: &str| (!t.is_empty()).then(|| t.to_owned());
        let moves = moves.iter().map(|&(minute, kind, from, to)| Move {
            at: (start + chrono::Duration::minutes(minute)).to_rfc3339(),
            kind: kind.into(),
            from: text(from),
            to: text(to),
            reason: (to == "BLOCKED").then(|| "it asks\nmore".into()),
        });
        History {
            ticket: Ticket::new(1, "me/app".into(), 1, String::new(), Origin::Manual),
            created_at: start.to_rfc3339(),
            moves: moves.collect(),
        }
    }

    fn count(histories: &[History]) -> Work {
        let period = Period {
            from: time("2026-12-21T00:00:00Z").unwrap(),
            to: time("2026-12-28T00:00:00Z").unwrap(),
        };
        Work::count(histories, period)
    }

    #[test]
    fn splits_the_time_of_a_merged_ticket() {
        let work = count(&[history(&[
            (5, "STATE", "QUEUED", "IMPLEMENTING"),
            (25, "STATE", "IMPLEMENTING", "CHECKING"),
            (35, "STATE", "CHECKING", "AWAITING_REVIEW"),
            // The feedback of a review: the event does not say where to.
            (65, "STATE", "AWAITING_REVIEW", ""),
            (70, "STATE", "ADDRESSING_REVIEW", "AWAITING_REVIEW"),
            (80, "STATE", "", "DONE"),
        ])]);
        assert_eq!((work.merged, work.unattended), (1, 1));
        assert_eq!(work.pull_request_secs, [35 * 60]);
        assert_eq!(work.merged_secs, [80 * 60]);
        assert_eq!(work.checks_first_time, Passed { passed: 1, of: 1 });
        let spent = Spent {
            agent: 25 * 60,
            checks: 10 * 60,
            person: 40 * 60,
            other: 5 * 60,
        };
        assert_eq!(work.time_secs, spent);
    }

    #[test]
    fn a_stop_waits_until_a_person_ends_it() {
        let work = count(&[history(&[
            (5, "STATE", "QUEUED", "CHECKING"),
            (6, "CHECK_FAILED", "", ""),
            (10, "STATE", "CHECKING", "BLOCKED"),
            (30, "UNBLOCKED", "", ""),
            (40, "STATE", "CHECKING", "AWAITING_REVIEW"),
            (50, "STATE", "", "DONE"),
        ])]);
        assert_eq!(work.answers_secs, [20 * 60]);
        assert_eq!((work.merged, work.unattended, work.blocked), (1, 0, 1));
        assert_eq!(work.checks_first_time, Passed { passed: 0, of: 1 });
        // Unblocked, it goes on with the checks.
        assert_eq!(work.time_secs.checks, 15 * 60);
        let reason = Some("it asks".to_owned());
        assert_eq!(work.blocks, [Blocks { reason, count: 1 }]);
    }

    #[test]
    fn a_ticket_closed_while_it_waits_got_no_answer() {
        let work = count(&[history(&[
            (10, "STATE", "IMPLEMENTING", "BLOCKED"),
            (30, "STATE", "BLOCKED", "CANCELLED"),
        ])]);
        assert_eq!((work.cancelled.as_slice(), work.merged), (&[1][..], 0));
        assert!(work.answers_secs.is_empty());
    }

    #[test]
    fn counts_only_what_happened_in_the_period() {
        let week = 7 * 24 * 60;
        let work = count(&[history(&[
            (10, "STATE", "IMPLEMENTING", "BLOCKED"),
            (week, "UNBLOCKED", "", ""),
            (week + 5, "STATE", "", "DONE"),
        ])]);
        assert_eq!((work.blocked, work.merged), (1, 0));
        assert!(work.answers_secs.is_empty());
    }
}
