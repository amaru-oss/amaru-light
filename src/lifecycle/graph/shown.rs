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
/// Guidance goes before those checks, in the step's own state: its turn needs a
/// worker slot, which remote checks do not take. It is read only for a step that
/// has checks to run first.
pub(super) fn step_state(svc: &Services, ticket: &Ticket, node: &Node) -> Result<State> {
    let own = own_state(ticket, node);
    let NodeKind::System(s) = &node.kind else {
        return Ok(own);
    };
    let rechecks = ticket.recheck.is_due()
        && matches!(
            acting(ticket, s.action),
            SystemAction::SelfReview | SystemAction::Publish
        )
        && svc.store.pending_guidance(ticket.id)?.is_empty();
    Ok(if rechecks { State::Checking } else { own })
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
fn active_state(svc: &Services, ticket: &Ticket, run: &Active<'_>) -> Result<Option<State>> {
    let working = run.steps.iter().find(|s| s.status == StepStatus::Running);
    let node = working.map(|s| s.node.clone()).or_else(|| {
        let planned = super::plan_steps(run.steps);
        plan::eligible(&planned).first().map(|s| s.node.clone())
    });
    // A review step whose base moved has to publish first.
    let waits = || super::reviewing(run.graph, run.steps, run.open).map(|s| s.node.clone());
    if let Some(node) = node.or_else(waits) {
        let node = run.graph.node(&node);
        return node.map(|n| step_state(svc, ticket, n)).transpose();
    }
    Ok((!run.open.is_empty()).then_some(State::Blocked))
}

/// The state a run that ended with `status` leaves its ticket in; none while it
/// is active. A run that failed, or that a person ended by rejecting a step,
/// stops the ticket for a person.
pub(super) const fn left_by(status: RunStatus, rejected: bool) -> Option<State> {
    match status {
        RunStatus::Succeeded => Some(State::Done),
        RunStatus::Failed => Some(State::Blocked),
        RunStatus::Cancelled if rejected => Some(State::Blocked),
        RunStatus::Cancelled => Some(State::Cancelled),
        RunStatus::Running | RunStatus::Suspended => None,
    }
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
        return Ok(left_by(run.status, human::rejected(svc, &run)?));
    }
    // The run knows whether it has open requests; most idle ones have none.
    let open = if run.waiting {
        svc.store.interventions(None, Some(run.id), true)?
    } else {
        Vec::new()
    };
    let active = Active {
        graph: &run_graph(svc, &run)?,
        steps: &svc.store.steps(run.id)?,
        open: &open,
    };
    active_state(svc, ticket, &active)
}

/// The state the ticket's run says it is in, when that is not the one stored
/// on the ticket.
pub fn disagreement(svc: &Services, ticket: &Ticket) -> Result<Option<State>> {
    Ok(run_state(svc, ticket)?.filter(|s| *s != ticket.state))
}
