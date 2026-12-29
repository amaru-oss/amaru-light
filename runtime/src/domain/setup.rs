//! The first setup: what leads a new operator to a project that works.

use super::{Answer, Command, Render};
use chrono::{DateTime, Utc};

/// How the operator ended the first setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupOutcome {
    Finished,
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub completed: Option<(DateTime<Utc>, SetupOutcome)>,
    pub has_projects: bool,
}

impl Setup {
    /// Whether to lead the operator to it: nobody ended it, and there is no
    /// project.
    pub const fn is_needed(&self) -> bool {
        self.completed.is_none() && !self.has_projects
    }
}

/// Keeps how the first setup ended.
pub trait KeepsSetup: Send + Sync {
    fn state(&self) -> Answer<'_, Setup>;
    /// End it, unless it ended before: then that stays. Returns the answer for
    /// `command`: again the first one when it was done before.
    fn complete<'a>(
        &'a self,
        command: Command,
        outcome: SetupOutcome,
        answer: Render<'a, Setup>,
    ) -> Answer<'a, String>;
}
