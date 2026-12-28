//! Leaving alone what waits for an account's usage limit to reset
//! (`crate::lifecycle::limit` records the limits).

use super::{Scheduler, log};
use crate::ticket::Ticket;
use anyhow::Result;

impl Scheduler {
    /// Forget the limits that are over, and say so.
    pub(super) fn lift_limits(&self) -> Result<()> {
        let store = &self.svc().store;
        for limit in store.usage_limits()? {
            if !limit.holds() {
                store.clear_usage_limit(&limit.account)?;
                log(&format!(
                    "the usage limit of {} is over: its work can start again",
                    limit.logged_name()
                ));
            }
        }
        Ok(())
    }

    /// Whether `ticket` must not start for want of usage, as the page shows it.
    pub(super) fn waits_for_limit(&self, ticket: &Ticket) -> bool {
        let svc = self.svc();
        let Some(project) = svc.settings.project(&ticket.repo) else {
            return false;
        };
        // Starting the ticket after a failed read is safe: a turn on a
        // limited account is refused before the CLI starts.
        svc.waits_for_limit(project, ticket)
            .unwrap_or_else(|e| {
                log(&format!(
                    "{}: cannot tell whether it waits for a usage limit: {e:#}",
                    ticket.reference()
                ));
                None
            })
            .is_some()
    }

    /// Whether all of the agents `names` have usage left. When the database
    /// cannot say, they are taken to: a turn is refused if not.
    pub(super) fn have_usage(&self, names: &[String]) -> bool {
        match self.svc().limits_of(names) {
            Ok(limits) => limits.is_empty(),
            Err(e) => {
                log(&format!("cannot read the usage limits: {e:#}"));
                true
            }
        }
    }
}

#[cfg(test)]
mod tests;
