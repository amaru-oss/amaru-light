//! Ends what ran out of time. The times are in the store, so a time that passed
//! while Runtime was off counts on the next look.

use crate::domain::{Leases, Lost, ReadGraph};
use chrono::{DateTime, Utc};
use std::collections::BTreeSet;

/// One look after another. It says a problem once, and again when it came back.
#[derive(Debug, Default)]
pub struct Sweep {
    known: BTreeSet<String>,
}

impl Sweep {
    /// End what is due at `now`, and return the new problems.
    pub async fn run(
        &mut self,
        leases: &impl Leases,
        read: ReadGraph<'_>,
        now: DateTime<Utc>,
    ) -> Vec<String> {
        let mut found = BTreeSet::new();
        // Both can be true of one attempt. Then nobody knows whether it still ran.
        for lost in [Lost::Expired, Lost::Overdue] {
            match leases.end_lost(lost, read, now).await {
                Ok(ended) => found.extend(
                    ended
                        .problems
                        .into_iter()
                        .map(|(execution, problem)| format!("Execution {execution}: {problem:?}")),
                ),
                Err(problem) => {
                    found.insert(format!("{problem:?}"));
                }
            }
        }
        let new = found.difference(&self.known).cloned().collect();
        self.known = found;
        new
    }
}
