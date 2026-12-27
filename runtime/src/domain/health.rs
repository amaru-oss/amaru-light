//! Whether the process runs, and since when.

use chrono::{DateTime, Utc};
use std::time::Duration;

/// Where the process is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Ok,
    /// It takes no new work and finishes what it has.
    Stopping,
}

/// What anyone may know about the process: no project, path or credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    pub phase: Phase,
    pub started_at: DateTime<Utc>,
    /// Measured apart from `started_at`, whose clock can be set back.
    pub uptime: Duration,
}
