//! Fix-CI standalone action: fix CI failures on PRs without full lifecycle
//! adoption. Tracks attempts per (repo, pr_number, head_sha) in memory.

use crate::{
    lifecycle::Services,
    ticket::{Origin, Ticket},
};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::sync::Mutex;

/// Key for tracking fix attempts: one counter per (repo, PR, commit).
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct AttemptKey {
    repo: String,
    pr_number: u64,
    head_sha: String,
}

/// In-memory counter of fix-ci attempts per (repo, pr_number, head_sha).
#[derive(Debug, Default)]
pub struct FixAttempts {
    counts: Mutex<HashMap<AttemptKey, u32>>,
}

impl FixAttempts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an attempt and return the new count.
    pub fn record(&self, repo: &str, pr_number: u64, head_sha: &str) -> u32 {
        let key = AttemptKey {
            repo: repo.to_owned(),
            pr_number,
            head_sha: head_sha.to_owned(),
        };
        let mut counts = self
            .counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = counts.entry(key).or_insert(0);
        *count += 1;
        *count
    }

    /// The number of attempts so far for this combination.
    pub fn count(&self, repo: &str, pr_number: u64, head_sha: &str) -> u32 {
        let key = AttemptKey {
            repo: repo.to_owned(),
            pr_number,
            head_sha: head_sha.to_owned(),
        };
        let counts = self
            .counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        counts.get(&key).copied().unwrap_or(0)
    }

    /// Whether the max attempts have been reached.
    pub fn exhausted(&self, repo: &str, pr_number: u64, head_sha: &str, max: u32) -> bool {
        self.count(repo, pr_number, head_sha) >= max
    }
}

/// Create a fix-ci ticket for a PR. Used by the manual API endpoint.
pub async fn trigger(svc: &Services, repo: &str, pr_number: u64) -> Result<Ticket> {
    svc.settings
        .project(repo)
        .with_context(|| format!("{repo} is not a configured project"))?;
    if svc.store.open_ticket(repo, pr_number)?.is_some() {
        bail!("{repo}#{pr_number} already has an active ticket");
    }
    let title = format!("Fix CI on #{pr_number}");
    let ticket = svc
        .store
        .claim(repo, pr_number, &title, Origin::Signal)?
        .with_context(|| format!("could not create a ticket for {repo}#{pr_number}"))?;
    let mut t = ticket;
    t.reason = Some("dispatch:fix-ci".into());
    svc.store.save(&t)?;
    svc.store.event(
        t.id,
        "DISPATCHED",
        &serde_json::json!({
            "signal": "MANUAL", "workflow": "fix-ci",
        }),
    )?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Fake;

    #[test]
    fn tracks_attempts() {
        let attempts = FixAttempts::new();
        assert_eq!(attempts.count("me/app", 1, "abc"), 0);
        assert!(!attempts.exhausted("me/app", 1, "abc", 3));
        assert_eq!(attempts.record("me/app", 1, "abc"), 1);
        assert_eq!(attempts.record("me/app", 1, "abc"), 2);
        assert_eq!(attempts.record("me/app", 1, "abc"), 3);
        assert!(attempts.exhausted("me/app", 1, "abc", 3));
        assert_eq!(attempts.count("me/app", 1, "def"), 0);
        assert_eq!(attempts.count("me/app", 2, "abc"), 0);
    }

    #[test]
    fn different_shas_track_independently() {
        let attempts = FixAttempts::new();
        assert_eq!(attempts.record("me/app", 1, "sha1"), 1);
        assert_eq!(attempts.record("me/app", 1, "sha2"), 1);
        assert_eq!(attempts.record("me/app", 1, "sha1"), 2);
        assert!(!attempts.exhausted("me/app", 1, "sha1", 3));
        assert!(!attempts.exhausted("me/app", 1, "sha2", 3));
    }

    #[tokio::test]
    async fn trigger_creates_fix_ci_ticket() {
        let fake = Fake::new("").await;
        let ticket = trigger(&fake.svc, "me/app", 5).await.unwrap();
        assert_eq!(ticket.number, 5);
        assert_eq!(ticket.reason.as_deref(), Some("dispatch:fix-ci"));
        let err = trigger(&fake.svc, "me/app", 5).await;
        assert!(err.is_err(), "duplicate ticket should fail");
    }

    #[tokio::test]
    async fn trigger_rejects_unknown_project() {
        let fake = Fake::new("").await;
        let err = trigger(&fake.svc, "unknown/repo", 1).await;
        assert!(err.is_err());
    }
}
