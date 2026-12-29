//! Which Steps start next on a Host, and why the others wait.
//!
//! Work that began goes before work that did not, and what came nearest to done
//! goes first. So nothing starves: new work starts, the oldest first, only when
//! nothing that began waits. A Step that does not fit yet is not passed by a
//! smaller one that goes after it. One that goes before it, and gets ready later,
//! still takes the room: this ends, as no new work starts meanwhile.

use amaru_workflow::model::{EdgeOn, Graph, NodeKind, TerminalResult};
use chrono::{DateTime, Utc};
use std::{
    cmp::min,
    collections::{BTreeMap, VecDeque, btree_map::Entry},
    fmt,
};

/// What a Host has, or what a Step needs of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// How many Steps at once. A Step needs one.
    pub steps: u32,
    pub cpu_millis: u32,
    pub memory_bytes: u64,
}

/// A part of the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Steps,
    Cpu,
    Memory,
}

impl Room {
    const fn part(self, part: Part) -> u64 {
        match part {
            Part::Steps => self.steps as u64,
            Part::Cpu => self.cpu_millis as u64,
            Part::Memory => self.memory_bytes,
        }
    }

    /// What `need` lacks here, if it does not fit.
    fn lacks(self, need: Self) -> Option<Part> {
        // The number of Steps last: a Step that ends always helps with that one.
        let all = [Part::Cpu, Part::Memory, Part::Steps];
        all.into_iter()
            .find(|part| need.part(*part) > self.part(*part))
    }

    const fn without(self, need: Self) -> Self {
        Self {
            steps: self.steps.saturating_sub(need.steps),
            cpu_millis: self.cpu_millis.saturating_sub(need.cpu_millis),
            memory_bytes: self.memory_bytes.saturating_sub(need.memory_bytes),
        }
    }
}

/// What keeps a Step from starting although there is room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hold {
    SignedOut {
        account: String,
    },
    UsageLimit {
        account: String,
        until: Option<DateTime<Utc>>,
    },
}

/// A Step that is ready to start.
#[derive(Clone, Debug)]
pub struct Ready<I> {
    pub id: I,
    pub need: Room,
    /// Whether a Step of its Execution ran before.
    pub has_begun: bool,
    /// The nearest that its Execution came to done ([`nearest`]).
    pub left: usize,
    /// When it became ready.
    pub since: DateTime<Utc>,
    pub hold: Option<Hold>,
}

/// Why a Step waits, for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    Held(Hold),
    /// It would not fit on the empty Host either.
    TooBig {
        part: Part,
        need: u64,
        all: u64,
    },
    /// It is the next one, once there is room.
    Next {
        part: Part,
        need: u64,
        free: u64,
    },
    /// So many go before it.
    Behind(usize),
}

impl Part {
    /// What is needed is rounded up and what there is down, so that the two differ
    /// when it does not fit.
    fn say(self, need: u64, have: u64) -> (String, String) {
        const MIB: u64 = 1024 * 1024;
        match self {
            Self::Memory => (self.amount(need.div_ceil(MIB)), self.amount(have / MIB)),
            Self::Steps | Self::Cpu => (self.amount(need), self.amount(have)),
        }
    }

    fn amount(self, amount: u64) -> String {
        match self {
            Self::Steps => format!("room for {amount} Steps"),
            Self::Cpu => format!("{}.{:03} processors", amount / 1000, amount % 1000),
            Self::Memory => format!("{amount} MiB of memory"),
        }
    }
}

impl fmt::Display for Wait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Held(Hold::SignedOut { account }) => {
                write!(f, "The account {account} is not signed in.")
            }
            Self::Held(Hold::UsageLimit { account, until }) => {
                write!(f, "The account {account} has no usage left")?;
                match until {
                    Some(until) => write!(f, " until {}.", until.format("%F %R UTC")),
                    None => write!(f, "."),
                }
            }
            Self::TooBig { part, need, all } => {
                let (need, all) = part.say(*need, *all);
                write!(f, "It needs {need}, and this Host has {all} in all.")
            }
            Self::Next {
                part: Part::Steps, ..
            } => {
                write!(f, "It is next, and waits for a running Step to end.")
            }
            Self::Next { part, need, free } => {
                let (need, free) = part.say(*need, *free);
                write!(f, "It is next. It needs {need}, and {free} is free.")
            }
            Self::Behind(1) => write!(f, "One Step goes before it."),
            Self::Behind(count) => write!(f, "{count} Steps go before it."),
        }
    }
}

/// What starts now, in order, and why each of the others waits.
#[derive(Debug)]
pub struct Choice<I> {
    pub start: Vec<I>,
    pub wait: Vec<(I, Wait)>,
}

/// How near to done it came. New work is as far as its graph is long, which is no
/// reason to put it off: only its age counts.
const fn place<I>(one: &Ready<I>) -> usize {
    if one.has_begun { one.left } else { 0 }
}

/// Choose what of `ready` starts on a Host with `all` this room, of which `free`
/// is left.
pub fn choose<I: Ord>(all: Room, mut free: Room, mut ready: Vec<Ready<I>>) -> Choice<I> {
    ready.sort_by(|a, b| {
        let begun = b.has_begun.cmp(&a.has_begun);
        let near = place(a).cmp(&place(b));
        let old = a.since.cmp(&b.since);
        begun.then(near).then(old).then_with(|| a.id.cmp(&b.id))
    });
    let (mut start, mut wait) = (Vec::new(), Vec::new());
    let mut before = 0;
    for one in ready {
        let reason = if let Some(hold) = one.hold {
            Wait::Held(hold)
        } else if let Some(part) = all.lacks(one.need) {
            let (need, all) = (one.need.part(part), all.part(part));
            Wait::TooBig { part, need, all }
        } else if before > 0 {
            before += 1;
            Wait::Behind(before - 1)
        } else if let Some(part) = free.lacks(one.need) {
            before = 1;
            let (need, free) = (one.need.part(part), free.part(part));
            Wait::Next { part, need, free }
        } else {
            free = free.without(one.need);
            start.push(one.id);
            continue;
        };
        wait.push((one.id, reason));
    }
    Choice { start, wait }
}

/// The nearest to done that an Execution came which is ready at `now` and was at
/// `before`. Work that a review sends back keeps its place this way: its Steps are
/// further from the end again, but someone waits for it. A Step that it cannot come
/// back to does not count, as the way from there is not open any more.
pub fn nearest<'a>(graph: &Graph, now: &str, before: impl IntoIterator<Item = &'a str>) -> usize {
    let ahead = steps_to(graph, now);
    let before = before.into_iter().filter(|step| ahead.contains_key(step));
    let left = steps_left(graph, now);
    before.map(|step| steps_left(graph, step)).fold(left, min)
}

/// The fewest Steps from `step` to a good end of `graph`, or as many as it has
/// when none can be reached.
pub fn steps_left(graph: &Graph, step: &str) -> usize {
    let is_done = |id: &str| {
        let kind = graph.node(id).map(|node| &node.kind);
        matches!(kind, Some(NodeKind::Terminal(end)) if end.result == TerminalResult::Success)
    };
    let all = steps_to(graph, step).into_iter();
    let ends = all.filter_map(|(id, count)| is_done(id).then_some(count));
    ends.min().unwrap_or(graph.nodes.len())
}

/// How many Steps it takes from `step` to each one that can follow, when none
/// fails: the way out of a failure is short, but not the one that is meant.
fn steps_to<'a>(graph: &'a Graph, step: &'a str) -> BTreeMap<&'a str, usize> {
    let mut all = BTreeMap::from([(step, 0)]);
    let mut next = VecDeque::from([(step, 0)]);
    while let Some((from, count)) = next.pop_front() {
        let edges = graph.outgoing(from);
        for edge in edges.filter(|edge| !matches!(edge.on, EdgeOn::Failed | EdgeOn::Blocked)) {
            if let Entry::Vacant(new) = all.entry(edge.to.as_str()) {
                new.insert(count + 1);
                next.push_back((&edge.to, count + 1));
            }
        }
    }
    all
}

#[cfg(test)]
mod tests;
