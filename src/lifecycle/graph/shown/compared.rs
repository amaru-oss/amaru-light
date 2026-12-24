//! For the tests: the state a ticket's run says it is in, to compare with the one
//! stored on the ticket.

use super::{super::human, *};
use crate::db::RunQuery;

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

/// Whether a blocked ticket stopped for a request of its run, and not for a
/// reason of its own (an error, a review that makes no headway): the reason is
/// then the request's (`Job::rest`).
fn stopped_for_request(svc: &Services, ticket: &Ticket, run: &Run) -> Result<bool> {
    let requests = svc.store.interventions(None, Some(run.id), false)?;
    let reason = ticket.reason.as_deref();
    Ok(requests.iter().any(|i| reason == Some(&human::reason(i))))
}

/// The state the ticket's latest run says the ticket is in; none when it says
/// nothing about that. A ticket may be blocked for a reason of its own, whatever
/// its run was doing. One that is blocked for a request stays so only while a
/// request is open and nothing is ready to run. One that a person took up again
/// after its run ended gets a new run from its next job.
fn run_state(svc: &Services, ticket: &Ticket) -> Result<Option<State>> {
    let stopped = ticket.state == State::Blocked;
    if before_the_steps(ticket) {
        return Ok(None);
    }
    let Some(run) = latest_run(svc, ticket.id)? else {
        return Ok(None);
    };
    if !run.status.is_active() {
        let left = left_by(run.status, human::rejected(svc, &run)?);
        return Ok(left.filter(|_| !ticket.state.needs_slot()));
    }
    if stopped && !stopped_for_request(svc, ticket, &run)? {
        return Ok(None);
    }
    let active = Active::read(svc, &run)?;
    let state = match active.at_work(svc, ticket)? {
        Some(state) => Some(state),
        None => active.in_review(svc, ticket)?,
    };
    let waits = !active.open.is_empty();
    // Nothing is left of what stopped it: a job has to look at the run.
    let left = stopped.then_some(State::Implementing);
    Ok(state.or(if waits { Some(State::Blocked) } else { left }))
}

/// The state the ticket's run says it is in, when that is not the one stored
/// on the ticket.
pub fn disagreement(svc: &Services, ticket: &Ticket) -> Result<Option<State>> {
    Ok(run_state(svc, ticket)?.filter(|s| *s != ticket.state))
}
