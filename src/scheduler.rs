//! The daemon loop: claim work, keep tickets moving, watch pull requests.

use crate::{db::now, forge::Issue, lifecycle::Services};
use anyhow::Result;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};

/// How long a ticket rests after each error in a row before it is tried
/// again: an API outage, a rate limit or a dropped connection usually passes
/// within the hour. One more error after the last pause blocks the ticket.
const RETRY_PAUSES: [Duration; 4] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(60 * 60),
];

/// The errors in a row of one ticket, and when it may run again.
#[derive(Clone, Copy, Debug, Default)]
struct Errors {
    count: u32,
    retry_at: Option<Instant>,
}

/// Where new work comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intake {
    /// Issues matching each project's label and assignee selectors.
    Autonomous,
    /// Every open issue of one milestone, until none is left to start.
    Milestone { repo: String, milestone: String },
    /// Only tickets claimed by hand.
    Manual,
}

pub fn log(message: &str) {
    eprintln!("{} {message}", now());
}

/// Keeps tickets moving with at most `max_parallel` running at once.
pub struct Scheduler {
    svc: Arc<Services>,
    slots: Arc<Semaphore>,
    running: Arc<Mutex<HashMap<i64, watch::Sender<bool>>>>,
    errors: Arc<Mutex<HashMap<i64, Errors>>>,
    /// The pauses between retries; tests shorten them.
    retry_pauses: Vec<Duration>,
    intake: Intake,
}

impl std::fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduler")
            .field("intake", &self.intake)
            .finish_non_exhaustive()
    }
}

fn has_label(issue: &Issue, label: &str) -> bool {
    issue.labels.iter().any(|l| l.eq_ignore_ascii_case(label))
}

/// Sort key: priority label first, then milestone due date, then age.
fn rank(issue: &Issue, priority: &[String]) -> (usize, String, String) {
    let level = priority
        .iter()
        .position(|p| has_label(issue, p))
        .unwrap_or(priority.len());
    let due = issue.milestone_due.clone().unwrap_or_else(|| "~".into());
    (level, due, issue.created_at.clone())
}

fn lock<T>(mutex: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| anyhow::anyhow!("scheduler lock poisoned"))
}

impl Scheduler {
    pub fn new(svc: Arc<Services>, intake: Intake) -> Self {
        let slots = svc.settings.daemon.max_parallel;
        Self {
            svc,
            slots: Arc::new(Semaphore::new(slots)),
            running: Arc::default(),
            errors: Arc::default(),
            retry_pauses: RETRY_PAUSES.to_vec(),
            intake,
        }
    }

    /// Poll until `stop` is set, or until a milestone drain has nothing left.
    pub async fn run(self: Arc<Self>, mut stop: watch::Receiver<bool>) -> Result<()> {
        let interval = self.svc.settings.daemon.poll_interval.0;
        loop {
            if let Err(e) = self.tick().await {
                log(&format!("poll failed: {e:#}"));
            }
            if self.intake != Intake::Autonomous && self.drained()? {
                log("done: every ticket has a pull request or needs a human");
                return Ok(());
            }
            tokio::select! {
                () = tokio::time::sleep(interval) => {}
                _ = stop.wait_for(|s| *s) => return Ok(()),
            }
        }
    }

    /// One round: check that the agents are signed in, claim new work,
    /// update tickets, start what can run, and delete the worktrees of
    /// tickets that are finished.
    pub async fn tick(self: &Arc<Self>) -> Result<()> {
        let result = self.poll().await;
        // Even when GitHub cannot be reached, the disk is freed.
        if let Err(e) = self.sweep().await {
            log(&format!("worktree cleanup failed: {e:#}"));
        }
        result
    }

    async fn poll(self: &Arc<Self>) -> Result<()> {
        self.check_agents().await;
        self.claim_new().await?;
        for ticket in self.svc.store.unfinished()? {
            if let Err(e) = Box::pin(self.maintain(ticket)).await {
                log(&format!("ticket update failed: {e:#}"));
            }
        }
        self.dispatch()
    }

    /// Delete the worktrees no unfinished ticket uses, build output and all.
    /// The first poll after a start also catches what older versions left.
    async fn sweep(&self) -> Result<()> {
        let running = lock(&self.running)?.keys().copied().collect();
        let options = crate::cleanup::Sweep {
            running,
            ..Default::default()
        };
        for gone in crate::cleanup::sweep(&self.svc, &options).await? {
            let path = gone.path.display();
            match gone.error {
                Some(e) => log(&format!("cannot remove the worktree {path}: {e}")),
                None => log(&format!(
                    "removed the worktree {path} ({})",
                    crate::cleanup::human(gone.bytes)
                )),
            }
        }
        Ok(())
    }

    fn is_running(&self, id: i64) -> Result<bool> {
        Ok(lock(&self.running)?.contains_key(&id))
    }

    fn drained(&self) -> Result<bool> {
        // Work cannot start while an agent is signed out: wait for it.
        if !self.svc.settings.projects.iter().all(|p| self.can_work(p)) {
            return Ok(false);
        }
        let busy = self
            .svc
            .store
            .unfinished()?
            .iter()
            .any(|t| t.state.needs_slot());
        Ok(!busy && lock(&self.running)?.is_empty())
    }
}

mod intake;
mod maintain;
mod run;
mod sign_in;

#[cfg(test)]
mod tests;
