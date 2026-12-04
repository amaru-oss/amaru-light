//! Keeping unfinished tickets in step with GitHub and with the operator.

use super::{Scheduler, has_label, lock, log};
use crate::{
    lifecycle::{BLOCKED_LABEL, finish, poll_review, unblock, waiting_for},
    settings::Retention,
    ticket::{State, Ticket},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};

impl Scheduler {
    /// Cancel, unblock, clean up, or poll the pull request of one ticket.
    pub(super) async fn maintain(&self, mut ticket: Ticket) -> Result<()> {
        if self.is_running(ticket.id)? {
            return self.forward_stop(&ticket);
        }
        let issue = self.svc.source.issue(&ticket.repo, ticket.number).await?;
        if !issue.open && !self.tests_elsewhere(&ticket) {
            return self.closed(ticket).await;
        }
        match ticket.state {
            State::Blocked
                if ticket.labels.iter().any(|l| l == BLOCKED_LABEL)
                    && !has_label(&issue, BLOCKED_LABEL) =>
            {
                unblock(&mut ticket);
                log(&format!("{} unblocked", ticket.reference()));
                self.svc.store.save(&ticket)
            }
            State::Blocked => self.clean_up(ticket).await,
            State::Waiting => self.wake(ticket, &issue.blocked_by),
            State::AwaitingReview if self.has_guidance(&ticket)? => self.take_guidance(ticket),
            State::AwaitingReview => poll_review(&self.svc, ticket).await.map(|_| ()),
            _ => Ok(()),
        }
    }

    /// Queue a waiting ticket again once what it waits for is there.
    fn wake(&self, mut ticket: Ticket, blocked_by: &[u64]) -> Result<()> {
        let project = self
            .svc
            .settings
            .project(&ticket.repo)
            .context("unknown project")?;
        let reason = waiting_for(&self.svc, project, blocked_by)?;
        if reason.is_some() {
            if reason != ticket.reason {
                ticket.reason = reason;
                self.svc.store.save(&ticket)?;
            }
            return Ok(());
        }
        ticket.state = State::Queued;
        ticket.reason = None;
        log(&format!("{}: no longer waiting", ticket.reference()));
        self.svc.store.save(&ticket)?;
        let payload = serde_json::json!({ "from": State::Waiting, "to": State::Queued });
        self.svc.store.event(ticket.id, "STATE", &payload)
    }

    /// A closed issue ends its ticket. Merging a pull request that says
    /// "Closes #N" closes the issue too, often before the ticket sees the
    /// merge: the ticket is then done, not cancelled.
    async fn closed(&self, mut ticket: Ticket) -> Result<()> {
        if let Some(number) = ticket.pr_number
            && self.svc.forge.pr(&ticket.repo, number).await?.merged
        {
            finish(&self.svc, &mut ticket).await?;
            log(&format!(
                "{}: pull request merged; done",
                ticket.reference()
            ));
            return Ok(());
        }
        ticket.state = State::Cancelled;
        log(&format!("{} was closed; cancelled", ticket.reference()));
        self.svc.store.save(&ticket)
    }

    /// Tests written for another repository's issue or pull request
    /// outlive it: merging the pull request there closes it, and that is when
    /// the tests matter. Their own pull request ends them.
    fn tests_elsewhere(&self, ticket: &Ticket) -> bool {
        self.svc
            .settings
            .project(&ticket.repo)
            .is_some_and(|p| p.tickets_from.is_some())
    }

    fn has_guidance(&self, ticket: &Ticket) -> Result<bool> {
        Ok(!self.svc.store.pending_guidance(ticket.id)?.is_empty())
    }

    /// Wake a ticket that waits for review because the operator has guidance
    /// for its agent: it runs the guidance turn and the checks, and pushes.
    fn take_guidance(&self, mut ticket: Ticket) -> Result<()> {
        ticket.state = State::Checking;
        log(&format!("{}: guidance for the agent", ticket.reference()));
        self.svc.store.save(&ticket)?;
        let payload = serde_json::json!({ "from": State::AwaitingReview, "to": State::Checking });
        self.svc.store.event(ticket.id, "STATE", &payload)
    }

    /// Stop a running ticket that was cancelled, whose agent has new
    /// guidance waiting, or whose checks the operator skipped: the scheduler
    /// then starts it again, guidance first.
    fn forward_stop(&self, ticket: &Ticket) -> Result<()> {
        let stored = self.svc.store.get(ticket.id)?.context("ticket vanished")?;
        // Before the first agent turn there is nothing to interrupt: the
        // guidance goes into that turn's prompt.
        let early = matches!(stored.state, State::Queued | State::Preparing);
        let guided = !early && self.has_guidance(ticket)?;
        // Checks the operator skipped stop at once; an agent turn does not.
        let skipped =
            stored.state == State::Checking && self.svc.store.wants_check_skip(ticket.id)?;
        if (stored.state == State::Cancelled || guided || skipped)
            && let Some(stop) = lock(&self.running)?.get(&ticket.id)
        {
            // The job may have finished in the meantime; nothing to stop then.
            let _ = stop.send(true);
        }
        Ok(())
    }

    /// Remove the worktree of a ticket blocked for longer than the retention.
    async fn clean_up(&self, mut ticket: Ticket) -> Result<()> {
        let project = self
            .svc
            .settings
            .project(&ticket.repo)
            .context("unknown project")?;
        let Retention::For(keep) = project.workspace.keep_blocked else {
            return Ok(());
        };
        let Some(since) = ticket.blocked_at.as_deref() else {
            return Ok(());
        };
        let since: DateTime<Utc> = since.parse()?;
        let expired = Utc::now()
            .signed_duration_since(since)
            .to_std()
            .unwrap_or_default()
            >= keep;
        if let (true, Some(worktree)) = (expired, ticket.worktree.take()) {
            self.svc.workspace.remove(&ticket.repo, &worktree).await?;
            self.svc.store.save(&ticket)?;
            log(&format!(
                "{}: removed the blocked worktree",
                ticket.reference()
            ));
        }
        Ok(())
    }
}
