//! The dispatch loop: subscribe to signals, match rules, create tickets.

use super::{Scheduler, log};
use crate::{
    dispatch::{self, QueueAction},
    signal::{Signal, SignalEvent},
    ticket::{Origin, State, Ticket},
};
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

/// Signals that can both wake a tracking ticket and start a new workflow.
/// The others wake only (pull-request state changes) or create only (issue
/// signals, handled by the dispatch rules).
const fn also_dispatches(signal: &Signal) -> bool {
    matches!(signal, Signal::Opened | Signal::Labeled)
}

const fn is_issue_signal(signal: &Signal) -> bool {
    matches!(
        signal,
        Signal::IssueOpened | Signal::IssueClosed | Signal::IssueLabeled
    )
}

impl Scheduler {
    /// Process a signal event: wake the ticket that tracks the pull request,
    /// scan queued tickets for cancellation or superseding, then match
    /// dispatch rules and create a ticket when a rule fires.
    pub fn handle_signal(self: &Arc<Self>, event: &SignalEvent) -> Result<()> {
        let svc = self.svc();
        let Some(project) = svc.settings.project(&event.repo) else {
            return Ok(());
        };
        // A pull-request signal wakes the ticket already tracking it so it
        // reacts to the change now instead of at the next poll.
        let woke = self.wake_tracking_ticket(event)?;
        let rules = &project.rules;
        if rules.is_empty() {
            return Ok(());
        }
        self.apply_queue_actions(event)?;
        // A wake-only signal that found its ticket does not also dispatch a
        // new one; OPENED and LABELED may do both.
        if woke && !also_dispatches(&event.signal) {
            return Ok(());
        }
        let Some(rule) = dispatch::match_rule(rules, event) else {
            return Ok(());
        };
        if rule.workflow == "ignore" {
            return Ok(());
        }
        self.create_dispatched(event, &rule.workflow)
    }

    /// Wake the unfinished ticket that tracks this event's pull request, if
    /// any: record the signal for the next maintenance and queue it now.
    /// A pull request that closed or merged also stops a running agent at
    /// once (the work is moot); other signals leave the current turn to
    /// finish. Returns whether a ticket was woken.
    fn wake_tracking_ticket(self: &Arc<Self>, event: &SignalEvent) -> Result<bool> {
        if is_issue_signal(&event.signal) {
            return Ok(false);
        }
        let Some(ticket) = self.ticket_for_pr(&event.repo, event.number)? else {
            return Ok(false);
        };
        let signal = dispatch::signal_name(&event.signal);
        self.svc().store.set_pending_signal(ticket.id, signal)?;
        self.svc()
            .store
            .event(ticket.id, "SIGNAL", &json!({ "signal": signal }))?;
        if matches!(event.signal, Signal::Closed | Signal::Merged) && self.is_running(ticket.id) {
            self.interrupt(ticket.id);
        }
        self.queue_wake(ticket.id);
        Ok(true)
    }

    /// The unfinished ticket tracking a pull request number, whether adopted
    /// (its own number is the pull request's) or opened for an issue (its
    /// `pr_number`).
    fn ticket_for_pr(&self, repo: &str, pr: u64) -> Result<Option<Ticket>> {
        Ok(self.svc().store.unfinished()?.into_iter().find(|t| {
            t.repo.eq_ignore_ascii_case(repo)
                && (t.pr_number == Some(pr) || (t.number_is_pr() && t.number == pr))
        }))
    }

    fn create_dispatched(self: &Arc<Self>, event: &SignalEvent, workflow: &str) -> Result<()> {
        let svc = self.svc();
        let signal = dispatch::signal_name(&event.signal);
        let store = &svc.store;
        let title = format!("{signal} on #{}", event.number);
        let ticket = store.claim(&event.repo, event.number, &title, Origin::Signal)?;
        if let Some(ref ticket) = ticket {
            let ctx = dispatch::assemble_context(self.cache(), &event.repo, event);
            let mut t = ticket.clone();
            t.reason = Some(format!("dispatch:{workflow}"));
            store.save(&mut t)?;
            store.event(
                ticket.id,
                "DISPATCHED",
                &json!({
                    "signal": signal, "workflow": workflow, "context": ctx,
                }),
            )?;
            log(&format!(
                "{repo}#{number}: {signal} -> workflow '{workflow}'",
                repo = event.repo,
                number = event.number,
            ));
        }
        Ok(())
    }

    fn apply_queue_actions(self: &Arc<Self>, event: &SignalEvent) -> Result<()> {
        let svc = self.svc();
        let tickets = svc.store.unfinished()?;
        let actions = dispatch::scan_queued(&tickets, &event.repo, event.number, &event.signal);
        for (id, action) in actions {
            self.apply_one(id, action, event)?;
        }
        Ok(())
    }

    fn apply_one(&self, id: i64, action: QueueAction, event: &SignalEvent) -> Result<()> {
        if action == QueueAction::Keep {
            return Ok(());
        }
        let Some(mut ticket) = self.svc().store.get(id)? else {
            return Ok(());
        };
        let signal = dispatch::signal_name(&event.signal);
        let kind = if action == QueueAction::Cancel {
            "cancelled"
        } else {
            "superseded"
        };
        ticket.state = State::Cancelled;
        ticket.reason = Some(format!("{kind} by {signal} on #{}", event.number));
        self.svc().store.save(&mut ticket)?;
        let event_name = if action == QueueAction::Cancel {
            "CANCELLED_BY_SIGNAL"
        } else {
            "SUPERSEDED_BY_SIGNAL"
        };
        self.svc().store.event(
            id,
            event_name,
            &json!({ "signal": signal, "number": event.number }),
        )?;
        log(&format!("{}: {kind} ({signal})", ticket.reference()));
        Ok(())
    }
}
