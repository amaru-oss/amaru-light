//! What an agent is made of. As in `workflows`, a change first locks the rows
//! that it is about.

mod accounts;
mod drivers;
mod profiles;
mod resources;
mod roles;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use accounts::BUSY as ACCOUNT_BUSY;
pub(super) use accounts::lock as lock_account;
#[cfg(test)]
pub(super) use drivers::BUSY;
pub(super) use drivers::lock as lock_driver;
pub(super) use profiles::lock as lock_profile;

/// Whether an operation runs for a record.
const RUNNING: &str = "SELECT count(*) FROM operations WHERE subject = $1 AND state = 'running'";
