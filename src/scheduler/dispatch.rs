//! The dispatch loop: subscribe to signals, match rules, create tickets.

use super::{Scheduler, log};
use crate::{
    dispatch::{self, QueueAction},
    forge::Issue,
    signal::{Signal, SignalContext, SignalEvent},
    ticket::{Kind, Origin, State, Ticket},
};
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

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
        // A signal that already woke its tracking ticket does not also dispatch
        // a second one for the same pull request.
        if woke {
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

    /// Create a ticket for a rule that fired. Issue signals create an issue
    /// ticket of the project's issue kind that runs the named workflow. Pull
    /// request signals that reach here found no ticket to wake: dispatching an
    /// untracked pull request into a workflow means adopting it, which needs a
    /// babysit/takeover choice a person makes, so it is left to a human for now.
    fn create_dispatched(self: &Arc<Self>, event: &SignalEvent, workflow: &str) -> Result<()> {
        let svc = self.svc();
        let signal = dispatch::signal_name(&event.signal);
        let Some(project) = svc.settings.project(&event.repo) else {
            return Ok(());
        };
        let SignalContext::Issue(issue_state) = &event.context else {
            log(&format!(
                "{}#{}: {signal} matched a rule, but Amaru does not yet adopt an untracked \
                 pull request into a workflow; claim it by hand to work on it",
                event.repo, event.number
            ));
            return Ok(());
        };
        // Use the project's issue kind, never Kind::GitHub blindly: a GitHub
        // number must not be claimed as a Jira or external issue. Jira projects
        // raise no issue signals (their issues are not polled from GitHub).
        let kind = Kind::issues_of(project);
        let issue = issue_from_state(issue_state);
        let Some(ticket) = svc
            .store
            .claim_issue(&event.repo, &kind, &issue, Origin::Signal)?
        else {
            return Ok(());
        };
        self.start_dispatched(ticket, workflow, event)
    }

    /// Point a freshly claimed ticket at `workflow` and record the dispatch.
    fn start_dispatched(
        self: &Arc<Self>,
        mut ticket: Ticket,
        workflow: &str,
        event: &SignalEvent,
    ) -> Result<()> {
        let svc = self.svc();
        let signal = dispatch::signal_name(&event.signal);
        let ctx = dispatch::assemble_context(self.cache(), &event.repo, event);
        ticket.workflow = Some(workflow.to_owned());
        ticket.reason = Some(format!("dispatch:{workflow}"));
        svc.store.save(&mut ticket)?;
        svc.store.event(
            ticket.id,
            "DISPATCHED",
            &json!({ "signal": signal, "workflow": workflow, "context": ctx }),
        )?;
        log(&format!(
            "{repo}#{number}: {signal} -> workflow '{workflow}'",
            repo = event.repo,
            number = event.number,
        ));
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
        // Only the job that owns a ticket changes it once it is running
        // (AGENTS.md). `scan_queued` already keeps to QUEUED tickets, but a job
        // may have picked one up between the scan and here: skip it then and
        // let the job settle it.
        if self.is_running(id) {
            return Ok(());
        }
        let Some(mut ticket) = self.svc().store.get(id)? else {
            return Ok(());
        };
        if ticket.state != State::Queued {
            return Ok(());
        }
        let signal = dispatch::signal_name(&event.signal);
        let (kind, event_name) = action_words(action);
        ticket.state = State::Cancelled;
        ticket.reason = Some(format!("{kind} by {signal} on #{}", event.number));
        self.svc().store.save(&mut ticket)?;
        self.svc().store.event(
            id,
            event_name,
            &json!({ "signal": signal, "number": event.number }),
        )?;
        log(&format!("{}: {kind} ({signal})", ticket.reference()));
        Ok(())
    }
}

/// The ticket reason word and the event name for a queue action.
const fn action_words(action: QueueAction) -> (&'static str, &'static str) {
    match action {
        QueueAction::Cancel => ("cancelled", "CANCELLED_BY_SIGNAL"),
        _ => ("superseded", "SUPERSEDED_BY_SIGNAL"),
    }
}

/// The issue a dispatched ticket works on, from the signal's cached state.
fn issue_from_state(state: &crate::scheduler::cache::IssueState) -> Issue {
    Issue {
        number: state.number,
        title: state.title.clone(),
        author: state.author.clone(),
        labels: state.labels.clone(),
        assignees: state.assignee.clone().into_iter().collect(),
        milestone: state.milestone.clone(),
        created_at: state.created_at.clone(),
        open: true,
        ..Issue::default()
    }
}
