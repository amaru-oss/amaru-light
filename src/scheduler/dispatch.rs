//! The dispatch loop: subscribe to signals, match rules, create tickets.

use super::{Scheduler, log};
use crate::{
    dispatch::{self, QueueAction},
    signal::{Signal, SignalContext, SignalEvent},
    ticket::{Origin, State},
};
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

impl Scheduler {
    /// Process a signal event: scan queued tickets for cancellation or
    /// superseding, then match dispatch rules (including rules generated
    /// from the intake config) and create a ticket when a rule fires.
    pub async fn handle_signal(self: &Arc<Self>, event: &SignalEvent) -> Result<()> {
        let svc = self.svc();
        let Some(project) = svc.settings.project(&event.repo) else {
            return Ok(());
        };
        let rules = dispatch::effective_rules(project);
        if rules.is_empty() {
            return Ok(());
        }
        self.apply_queue_actions(event)?;
        let Some(rule) = dispatch::match_rule(&rules, event) else {
            return Ok(());
        };
        if rule.workflow == "ignore" {
            return Ok(());
        }
        self.create_dispatched(event, &rule.workflow).await
    }

    async fn create_dispatched(
        self: &Arc<Self>,
        event: &SignalEvent,
        workflow: &str,
    ) -> Result<()> {
        let svc = self.svc();
        let store = &svc.store;
        if store.open_ticket(&event.repo, event.number)?.is_some() {
            return Ok(());
        }
        let is_issue = is_issue_signal(&event.signal);
        if is_issue && let Some(project) = svc.settings.project(&event.repo) {
            let issue = issue_from_context(&event.context, event.number);
            if !self.can_start(project, &issue).await? {
                return Ok(());
            }
        }
        let origin = if is_issue {
            Origin::Autonomous
        } else {
            Origin::Signal
        };
        let title = event_title(event);
        let ticket = store.claim(&event.repo, event.number, &title, origin)?;
        if let Some(ref ticket) = ticket {
            self.record_dispatch(ticket, event, workflow)?;
        }
        Ok(())
    }

    fn record_dispatch(
        &self,
        ticket: &crate::ticket::Ticket,
        event: &SignalEvent,
        workflow: &str,
    ) -> Result<()> {
        let signal = dispatch::signal_name(&event.signal);
        let ctx = dispatch::assemble_context(self.cache(), &event.repo, event);
        let mut t = ticket.clone();
        t.reason = Some(format!("dispatch:{workflow}"));
        self.svc().store.save(&t)?;
        self.svc().store.event(
            ticket.id,
            "DISPATCHED",
            &json!({ "signal": signal, "workflow": workflow, "context": ctx }),
        )?;
        log(&format!(
            "{repo}#{n}: {signal} -> workflow '{workflow}'",
            repo = event.repo,
            n = event.number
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
        self.svc().store.save(&ticket)?;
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

    /// Spawn a background task that subscribes to the signal channel and
    /// runs dispatch rules for each event.
    pub fn start_dispatch_loop(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let me = Arc::clone(self);
        let mut rx = self.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(event) => {
                        if let Err(e) = me.handle_signal(&event).await {
                            log(&format!("dispatch: {e:#}"));
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        log(&format!("dispatch: skipped {n} signals"));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        })
    }
}

fn event_title(event: &SignalEvent) -> String {
    match &event.context {
        SignalContext::Issue(i) if !i.title.is_empty() => i.title.clone(),
        _ => format!(
            "{} on #{}",
            dispatch::signal_name(&event.signal),
            event.number
        ),
    }
}

const fn is_issue_signal(signal: &Signal) -> bool {
    matches!(
        signal,
        Signal::IssueOpened | Signal::IssueClosed | Signal::IssueLabeled | Signal::IssueCommented
    )
}

/// Build a lightweight `Issue` from the signal context for `can_start`
/// precondition checks.
fn issue_from_context(ctx: &SignalContext, number: u64) -> crate::forge::Issue {
    match ctx {
        SignalContext::Issue(issue) => crate::forge::Issue {
            number,
            title: issue.title.clone(),
            labels: issue.labels.clone(),
            assignees: issue.assignee.iter().cloned().collect(),
            milestone: issue.milestone.clone(),
            open: true,
            created_at: issue.created_at.clone(),
            ..crate::forge::Issue::default()
        },
        SignalContext::Pr(_) => crate::forge::Issue {
            number,
            open: true,
            ..crate::forge::Issue::default()
        },
    }
}
