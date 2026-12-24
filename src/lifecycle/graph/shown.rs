//! The state a ticket's run says it is in, to compare with the state stored on
//! the ticket. Both record how far the work got; the stored one is what counts
//! today.

use super::{human, mirror, run_graph};
use crate::{
    db::RunQuery,
    lifecycle::Services,
    ticket::{State, Ticket},
    workflow::{
        model::{Graph, Node, NodeKind, SystemAction},
        plan::{self, RunStatus, StepStatus},
        records::{Intervention, Run, StepRun},
    },
};
use anyhow::Result;

/// What a system step does now. A step that waits for the review publishes
/// the branch first when its base moved (`Ticket::refresh`).
pub(super) const fn acting(ticket: &Ticket, action: SystemAction) -> SystemAction {
    match action {
        SystemAction::AwaitReview if ticket.refresh.is_due() => SystemAction::Publish,
        own => own,
    }
}

/// The ticket state that shows what a step does now.
pub(super) const fn own_state(ticket: &Ticket, node: &Node) -> State {
    match &node.kind {
        NodeKind::System(s) => mirror(acting(ticket, s.action)),
        _ => State::Implementing,
    }
}

/// The ticket state a step starts in: its own, or the checks when a self
/// review or publish step has to run them first (`Ticket::recheck`).
/// Guidance (`guided`) goes before those checks, in the step's own state: its
/// turn needs a worker slot, which remote checks do not take.
pub(super) const fn step_state(ticket: &Ticket, node: &Node, guided: bool) -> State {
    let own = own_state(ticket, node);
    let checks_first = match &node.kind {
        NodeKind::System(s) => matches!(
            acting(ticket, s.action),
            SystemAction::SelfReview | SystemAction::Publish
        ),
        _ => false,
    };
    if checks_first && ticket.recheck.is_due() && !guided {
        State::Checking
    } else {
        own
    }
}

/// Whether the ticket is where no step has started: queued, waiting for
/// another issue, being prepared, or blocked there. Its run, if it has one,
/// says nothing about that.
fn before_the_steps(ticket: &Ticket) -> bool {
    let at = match ticket.state {
        State::Blocked => ticket.blocked_from.unwrap_or(State::Queued),
        state => state,
    };
    matches!(at, State::Queued | State::Waiting | State::Preparing)
}

/// An active run as the store has it.
struct Active<'a> {
    graph: &'a Graph,
    steps: &'a [StepRun],
    open: &'a [Intervention],
}

/// The state an active run puts its ticket in: that of the step at work or
/// next, else a review it waits for, else a person it waits for. None when
/// nothing of that is there.
fn active_state(ticket: &Ticket, guided: bool, run: &Active<'_>) -> Option<State> {
    let working = run.steps.iter().find(|s| s.status == StepStatus::Running);
    let node = working.map(|s| s.node.clone()).or_else(|| {
        let planned = super::plan_steps(run.steps);
        plan::eligible(&planned).first().map(|s| s.node.clone())
    });
    // A review step whose base moved has to publish first.
    let waits = || super::reviewing(run.graph, run.steps, run.open).map(|s| s.node.clone());
    if let Some(node) = node.or_else(waits) {
        return Some(step_state(ticket, run.graph.node(&node)?, guided));
    }
    (!run.open.is_empty()).then_some(State::Blocked)
}

/// The state a run that ended leaves its ticket in.
fn ended_state(svc: &Services, run: &Run) -> Result<Option<State>> {
    Ok(match run.status {
        RunStatus::Succeeded => Some(State::Done),
        RunStatus::Failed => Some(State::Blocked),
        RunStatus::Cancelled => {
            let rejected = human::ending(svc, run)?.is_some_and(|e| e.rejected);
            Some(if rejected {
                State::Blocked
            } else {
                State::Cancelled
            })
        }
        RunStatus::Running | RunStatus::Suspended => None,
    })
}

/// The ticket's active run, else its newest one.
fn latest_run(svc: &Services, ticket: i64) -> Result<Option<Run>> {
    if let Some(run) = svc.store.active_run(ticket)? {
        return Ok(Some(run));
    }
    let query = RunQuery {
        ticket: Some(ticket),
        limit: 1,
        ..RunQuery::default()
    };
    Ok(svc.store.runs(&query)?.0.pop())
}

/// The state the ticket's latest run says the ticket is in; none when the
/// ticket has no run, or is where its run says nothing.
fn run_state(svc: &Services, ticket: &Ticket) -> Result<Option<State>> {
    if before_the_steps(ticket) {
        return Ok(None);
    }
    let Some(run) = latest_run(svc, ticket.id)? else {
        return Ok(None);
    };
    if !run.status.is_active() {
        return ended_state(svc, &run);
    }
    let guided = !svc.store.pending_guidance(ticket.id)?.is_empty();
    let active = Active {
        graph: &run_graph(svc, &run)?,
        steps: &svc.store.steps(run.id)?,
        open: &svc.store.interventions(None, Some(run.id), true)?,
    };
    Ok(active_state(ticket, guided, &active))
}

/// The state the ticket's run says it is in, when that is not the one stored
/// on the ticket.
pub fn disagreement(svc: &Services, ticket: &Ticket) -> Result<Option<State>> {
    Ok(run_state(svc, ticket)?.filter(|s| *s != ticket.state))
}
