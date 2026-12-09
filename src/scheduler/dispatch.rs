//! The dispatch loop: subscribe to signals, match rules, create tickets.

use super::{Scheduler, log};
use crate::{
    dispatch::{self, QueueAction},
    signal::SignalEvent,
    ticket::{Origin, State},
    web::events::SseEvent,
};
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

impl Scheduler {
    /// Process a signal event: scan queued tickets for cancellation or
    /// superseding, then match dispatch rules and create a ticket when a
    /// rule fires.
    pub fn handle_signal(self: &Arc<Self>, event: &SignalEvent) -> Result<()> {
        let svc = self.svc();
        let Some(project) = svc.settings.project(&event.repo) else {
            self.emit_sse_signal(event, None, None);
            return Ok(());
        };
        let rules = &project.rules;
        if rules.is_empty() {
            self.emit_sse_signal(event, None, None);
            return Ok(());
        }
        self.apply_queue_actions(event)?;
        let Some(rule) = dispatch::match_rule(rules, event) else {
            self.emit_sse_signal(event, None, None);
            return Ok(());
        };
        if rule.workflow == "ignore" {
            self.emit_sse_signal(event, None, None);
            return Ok(());
        }
        self.emit_sse_signal(event, Some(&rule.signal), Some(&rule.workflow));
        self.create_dispatched(event, &rule.workflow)
    }

    fn emit_sse_signal(
        &self,
        event: &SignalEvent,
        rule: Option<&str>,
        action: Option<&str>,
    ) {
        let signal_name = dispatch::signal_name(&event.signal);
        let _ = self.sse_tx.send(SseEvent::Signal {
            signal: signal_name.to_owned(),
            repo: event.repo.clone(),
            number: event.number,
            rule: rule.map(str::to_owned),
            action: action.map(str::to_owned),
        });
    }

    fn create_dispatched(self: &Arc<Self>, event: &SignalEvent, workflow: &str) -> Result<()> {
        let svc = self.svc();
        let signal = dispatch::signal_name(&event.signal);
        let store = &svc.store;
        if store.open_ticket(&event.repo, event.number)?.is_some() {
            return Ok(());
        }
        let title = format!("{signal} on #{}", event.number);
        let ticket = store.claim(&event.repo, event.number, &title, Origin::Signal)?;
        if let Some(ref ticket) = ticket {
            let ctx = dispatch::assemble_context(self.cache(), &event.repo, event);
            let mut t = ticket.clone();
            t.reason = Some(format!("dispatch:{workflow}"));
            store.save(&t)?;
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
                        if let Err(e) = me.handle_signal(&event) {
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
