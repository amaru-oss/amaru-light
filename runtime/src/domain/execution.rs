//! One run of a workflow: its state and the attempts of its Steps. This is the
//! only record of how far work is. The planner of `amaru-workflow` says what
//! follows a Step, and this says which changes of state there are.

use super::{Answer, Refusal};
use amaru_workflow::{
    model::{Graph, NodeKind},
    plan::{self, Advance, NewStep, Outcome, OutcomeKind, RunStatus, StepStatus},
};
use chrono::{DateTime, Utc};

/// Where an attempt at a Step is, in the words of the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    /// A join that waits for its other branches.
    Pending,
    Skipped,
    Refused,
    /// A person has to answer.
    AwaitingApproval,
    Queued,
    /// A Host has it, and did not start yet.
    Leased,
    Running,
    Succeeded,
    Failed,
    TimedOut,
    /// It was cut off, and can have had effects.
    Interrupted,
    Cancelled,
}

impl StepState {
    pub const ALL: [Self; 12] = [
        Self::Pending,
        Self::Skipped,
        Self::Refused,
        Self::AwaitingApproval,
        Self::Queued,
        Self::Leased,
        Self::Running,
        Self::Succeeded,
        Self::Failed,
        Self::TimedOut,
        Self::Interrupted,
        Self::Cancelled,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Skipped => "skipped",
            Self::Refused => "refused",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Queued => "queued",
            Self::Leased => "leased",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::Interrupted => "interrupted",
            Self::Cancelled => "cancelled",
        }
    }

    /// Whether a Host has the attempt.
    pub const fn is_held(self) -> bool {
        matches!(self, Self::Leased | Self::Running)
    }

    /// Whether a person has to say if it goes on.
    pub const fn is_cut_off(self) -> bool {
        matches!(self, Self::TimedOut | Self::Interrupted)
    }

    pub const fn is_over(self) -> bool {
        matches!(
            self,
            Self::Skipped | Self::Refused | Self::Succeeded | Self::Failed | Self::Cancelled
        )
    }

    /// The table of changes.
    pub const fn may_become(self, next: Self) -> bool {
        match self {
            Self::Pending => matches!(
                next,
                Self::Skipped
                    | Self::Refused
                    | Self::AwaitingApproval
                    | Self::Queued
                    | Self::Succeeded
                    | Self::Cancelled
            ),
            Self::AwaitingApproval => matches!(
                next,
                Self::Queued | Self::Succeeded | Self::Failed | Self::Cancelled
            ),
            Self::Queued => matches!(next, Self::Leased | Self::Succeeded | Self::Cancelled),
            Self::Leased => matches!(next, Self::Queued | Self::Running | Self::Cancelled),
            Self::Running => matches!(
                next,
                Self::Queued
                    | Self::Succeeded
                    | Self::Failed
                    | Self::TimedOut
                    | Self::Interrupted
                    | Self::Cancelled
            ),
            Self::TimedOut | Self::Interrupted => matches!(next, Self::Queued | Self::Cancelled),
            Self::Skipped | Self::Refused | Self::Succeeded | Self::Failed | Self::Cancelled => {
                false
            }
        }
    }

    /// What the planner calls it.
    const fn planned(self) -> StepStatus {
        match self {
            Self::Queued => StepStatus::Pending,
            Self::Leased | Self::Running => StepStatus::Running,
            Self::Pending | Self::AwaitingApproval | Self::TimedOut | Self::Interrupted => {
                StepStatus::Waiting
            }
            Self::Succeeded => StepStatus::Done,
            Self::Failed | Self::Refused => StepStatus::Failed,
            Self::Skipped | Self::Cancelled => StepStatus::Cancelled,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionState {
    /// Nothing ran yet.
    Queued,
    Running,
    /// Nothing runs until a person says something.
    Waiting,
    Succeeded,
    Failed,
    Cancelled,
}

impl ExecutionState {
    pub const ALL: [Self; 6] = [
        Self::Queued,
        Self::Running,
        Self::Waiting,
        Self::Succeeded,
        Self::Failed,
        Self::Cancelled,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub const fn is_over(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

/// One attempt at a Step.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    /// Its place in the Execution, from 1. A later attempt has a higher one.
    pub number: i64,
    /// The Step, as the graph names it.
    pub step: String,
    /// How many times the Execution came to the Step, this one included.
    pub visit: u32,
    pub attempt: u32,
    pub state: StepState,
    pub outcome: Option<Outcome>,
    /// The attempt that this one follows.
    pub follows: Option<i64>,
    /// Its result counts, but nothing follows from it: it was told to stop.
    pub stopping: bool,
    /// It ended, and no edge takes how. A person can try the Step again.
    pub stuck: bool,
}

/// How an Execution will end, once nothing runs any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ending {
    pub state: ExecutionState,
    pub why: Option<String>,
}

/// A change that the state does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotNow {
    /// There is no such attempt.
    Unknown,
    /// The Execution is over, or on its way there.
    Ending,
    /// The attempt is in a state that this does not follow.
    State(StepState),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Execution {
    pub state: ExecutionState,
    pub attempts: Vec<Attempt>,
    pub ending: Option<Ending>,
}

/// What an Execution starts with, and keeps.
#[derive(Clone, Copy, Debug)]
pub struct Pinned<'a> {
    pub project: &'a str,
    pub workflow: &'a str,
    pub version: i64,
    /// JSON of the contract.
    pub graph: &'a str,
    pub graph_digest: &'a str,
    /// JSON, with every default.
    pub settings: &'a str,
    pub settings_digest: &'a str,
}

/// When something began and ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
}

/// An Execution as it is kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub id: String,
    pub project: String,
    pub workflow: String,
    pub version: i64,
    pub graph: String,
    /// Goes up with each change.
    pub revision: i64,
    pub created_at: DateTime<Utc>,
    pub span: Span,
    /// Of each attempt, in their order.
    pub spans: Vec<Span>,
    pub execution: Execution,
}

/// Changes an Execution. After an error nothing is kept.
pub type Step<'a> = &'a (dyn Fn(&Graph, &mut Execution) -> Result<(), Refusal> + Send + Sync);

/// Reads the graph of a stored document.
pub type ReadGraph<'a> = &'a (dyn Fn(&str) -> Result<Graph, Refusal> + Send + Sync);

/// Keeps the Executions. A change and all that follows from it are kept
/// together, or not at all.
pub trait Executions: Send + Sync {
    /// Start one, and return its id.
    fn start<'a>(&'a self, with: Pinned<'a>, read: ReadGraph<'a>) -> Answer<'a, String>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Kept>;
    /// Make one change after another, also when they arrive together.
    fn change<'a>(&'a self, id: &'a str, read: ReadGraph<'a>, step: Step<'a>) -> Answer<'a, Kept>;
}

/// What a Host or a person says about an attempt.
#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    /// A Host takes it.
    Lease,
    /// The Host lost it before it started.
    Release,
    Begin,
    /// It ran, or a person answered.
    End(Box<Outcome>),
    TimeOut,
    /// Nobody knows how far it came.
    Interrupt,
    /// A person lets it go on.
    Resume,
    /// A person gives it up.
    Abandon,
    /// A person tries a stuck Step again.
    Retry,
}

impl Execution {
    /// Start at the first Step of `graph`.
    pub fn start(graph: &Graph) -> Result<Self, NotNow> {
        let mut new = Self {
            state: ExecutionState::Queued,
            attempts: Vec::new(),
            ending: None,
        };
        new.apply(plan::start_at(graph, &graph.start))?;
        // A graph that has nothing to do is over at once.
        let end = new.attempts.iter().find(|one| is_end(graph, one));
        if let Some(number) = end.map(|one| one.number) {
            new.end(graph, number, Outcome::default())?;
        }
        new.settle();
        Ok(new)
    }

    /// Take what `signal` says about the attempt `number`, and all that follows.
    /// After an error, throw this away: a part of it can have changed.
    pub fn take(&mut self, graph: &Graph, number: i64, signal: Signal) -> Result<(), NotNow> {
        let is_ending = self.ending.is_some();
        let one = self.attempt(number)?;
        match (signal, one.state) {
            (Signal::End(outcome), StepState::Running | StepState::AwaitingApproval) => {
                self.end(graph, number, *outcome)?;
            }
            (Signal::Abandon, state) if state.is_cut_off() => self.abandon(number)?,
            (Signal::Retry, _) if is_ending => return Err(NotNow::Ending),
            (Signal::Retry, _) if one.stuck => self.retry(number)?,
            (signal, _) => {
                let next = after(&signal, one).ok_or(NotNow::State(one.state))?;
                self.go(number, next)?;
            }
        }
        self.settle();
        Ok(())
    }

    /// End it for a person. What a Host has is told to stop, and the Execution
    /// is over when that did.
    pub fn cancel(&mut self) -> Result<(), NotNow> {
        if self.state.is_over() {
            return Err(NotNow::Ending);
        }
        self.stop(ExecutionState::Cancelled, None)?;
        self.settle();
        Ok(())
    }

    fn attempt(&mut self, number: i64) -> Result<&mut Attempt, NotNow> {
        let found = self.attempts.iter_mut().find(|one| one.number == number);
        found.ok_or(NotNow::Unknown)
    }

    fn go(&mut self, number: i64, next: StepState) -> Result<(), NotNow> {
        let one = self.attempt(number)?;
        if !one.state.may_become(next) {
            return Err(NotNow::State(one.state));
        }
        one.state = next;
        Ok(())
    }

    fn end(&mut self, graph: &Graph, number: i64, outcome: Outcome) -> Result<(), NotNow> {
        let ends = self.ending.is_some();
        let one = self.attempt(number)?;
        let kind = outcome.kind;
        one.outcome = Some(outcome);
        let goes_on = !one.stopping && !ends;
        let mut finished = planned(one);
        // Also when it failed: a condition right after it can ask for that.
        finished.status = StepStatus::Done;
        let next = match kind {
            _ if !goes_on => Advance::default(),
            OutcomeKind::Cancelled => Advance::suspended(),
            _ => plan::advance(graph, &self.planned_with(&finished), &finished),
        };
        let ended = match kind {
            OutcomeKind::Cancelled => StepState::Cancelled,
            OutcomeKind::Failed => StepState::Failed,
            _ if next.suspend => StepState::Failed,
            _ => StepState::Succeeded,
        };
        self.go(number, ended)?;
        self.attempt(number)?.stuck = next.suspend;
        self.apply(next)
    }

    /// The attempts for the planner, with `finished` as it is now: a condition
    /// can read its outcome.
    fn planned_with(&self, finished: &plan::Step) -> Vec<plan::Step> {
        let others = self.attempts.iter().map(planned);
        let all = others.map(|one| match one.id == finished.id {
            true => finished.clone(),
            false => one,
        });
        all.collect()
    }

    /// Make the changes that the planner asks for.
    fn apply(&mut self, next: Advance) -> Result<(), NotNow> {
        for (number, status, outcome) in next.update {
            if status == StepStatus::Done {
                self.go(number, StepState::Succeeded)?;
            }
            self.attempt(number)?.outcome = Some(outcome);
        }
        for number in next.cancel {
            self.call_off(number)?;
        }
        for new in next.create {
            let number = self.attempts.last().map_or(0, |last| last.number) + 1;
            self.attempts.push(created(number, new));
        }
        if let Some((status, why)) = next.finish {
            self.stop(ended_as(status), why)?;
        }
        Ok(())
    }

    /// Nothing new starts from now on. The first reason stays, but a person
    /// overrides the one of the graph.
    fn stop(&mut self, state: ExecutionState, why: Option<String>) -> Result<(), NotNow> {
        if self.ending.is_none() || state == ExecutionState::Cancelled {
            self.ending = Some(Ending { state, why });
        }
        let open = self.attempts.iter().filter(|one| !one.state.is_over());
        let open: Vec<i64> = open.map(|one| one.number).collect();
        open.into_iter()
            .try_for_each(|number| self.call_off(number))
    }

    fn call_off(&mut self, number: i64) -> Result<(), NotNow> {
        let one = self.attempt(number)?;
        if one.state.is_held() {
            one.stopping = true;
            return Ok(());
        }
        self.go(number, StepState::Cancelled)
    }

    /// The Step is over without a result, so only a person can go on from it.
    fn abandon(&mut self, number: i64) -> Result<(), NotNow> {
        self.go(number, StepState::Cancelled)?;
        self.attempt(number)?.stuck = true;
        Ok(())
    }

    fn retry(&mut self, number: i64) -> Result<(), NotNow> {
        let one = self.attempt(number)?;
        one.stuck = false;
        let new = NewStep {
            node: one.step.clone(),
            visit: one.visit,
            attempt: one.attempt + 1,
            status: StepStatus::Pending,
            outcome: None,
            from_step: Some(number),
        };
        self.apply(Advance {
            create: vec![new],
            ..Advance::default()
        })
    }

    /// The state of the whole, from that of its attempts.
    fn settle(&mut self) {
        let is = |state: fn(StepState) -> bool| self.attempts.iter().any(|one| state(one.state));
        let is_open = is(|state| !state.is_over());
        self.state = match &self.ending {
            Some(ending) if !is_open => ending.state,
            _ if is(StepState::is_held) => ExecutionState::Running,
            _ if is(|state| state == StepState::Queued) => match self.state {
                ExecutionState::Queued => ExecutionState::Queued,
                _ => ExecutionState::Running,
            },
            _ => ExecutionState::Waiting,
        };
    }
}

/// The state after a signal that nothing else follows from. What was told to
/// stop does not come back.
const fn after(signal: &Signal, one: &Attempt) -> Option<StepState> {
    Some(match (signal, one.state) {
        (Signal::Lease, StepState::Queued) => StepState::Leased,
        (Signal::Begin, StepState::Leased) => StepState::Running,
        (Signal::Release, StepState::Leased)
        | (Signal::TimeOut | Signal::Interrupt, StepState::Running)
            if one.stopping =>
        {
            StepState::Cancelled
        }
        (Signal::Release, StepState::Leased)
        | (Signal::Resume, StepState::TimedOut | StepState::Interrupted) => StepState::Queued,
        (Signal::TimeOut, StepState::Running) => StepState::TimedOut,
        (Signal::Interrupt, StepState::Running) => StepState::Interrupted,
        _ => return None,
    })
}

fn is_end(graph: &Graph, attempt: &Attempt) -> bool {
    let node = graph.node(&attempt.step);
    attempt.state == StepState::Queued
        && node.is_some_and(|node| matches!(node.kind, NodeKind::Terminal(_)))
}

const fn ended_as(status: RunStatus) -> ExecutionState {
    match status {
        RunStatus::Succeeded => ExecutionState::Succeeded,
        RunStatus::Cancelled => ExecutionState::Cancelled,
        RunStatus::Failed | RunStatus::Running | RunStatus::Suspended => ExecutionState::Failed,
    }
}

fn planned(one: &Attempt) -> plan::Step {
    plan::Step {
        id: one.number,
        node: one.step.clone(),
        visit: one.visit,
        attempt: one.attempt,
        status: one.state.planned(),
        outcome: one.outcome.clone(),
        from_step: one.follows,
    }
}

fn created(number: i64, new: NewStep) -> Attempt {
    let state = match (new.status, &new.outcome) {
        (StepStatus::Pending | StepStatus::Running, _) => StepState::Queued,
        // Only a join has something to keep while it waits.
        (StepStatus::Waiting, Some(_)) => StepState::Pending,
        (StepStatus::Waiting, None) => StepState::AwaitingApproval,
        (StepStatus::Done, _) => StepState::Succeeded,
        (StepStatus::Failed, _) => StepState::Failed,
        (StepStatus::Cancelled, _) => StepState::Cancelled,
    };
    Attempt {
        number,
        step: new.node,
        visit: new.visit,
        attempt: new.attempt,
        state,
        outcome: new.outcome,
        follows: new.from_step,
        stopping: false,
        stuck: false,
    }
}

#[cfg(test)]
mod tests;
