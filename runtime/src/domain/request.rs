//! What a caller asks for, and why it is not done.

use super::Answer;
use std::error::Error;

/// One request to change something. A caller that got no answer sends it again
/// with the same key, and it is done once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// The `operationId` of the contract. Each has its own keys.
    pub operation: &'static str,
    pub key: String,
    /// Of everything the caller asked for.
    pub digest: [u8; 32],
}

/// Keeps the answers of commands that change nothing here, such as a question to
/// another server: each is asked once.
pub trait KeepsAnswers: Send + Sync {
    /// The answer of `command`, when it was done before.
    fn find(&self, command: Command) -> Answer<'_, Option<String>>;
    /// Keep `answer`. Returns the first one, when another request with the same
    /// key was faster.
    fn keep(&self, command: Command, answer: String) -> Answer<'_, String>;
}

/// Where a request names another record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// The project that a new workflow belongs to.
    Project,
    /// The workflow that a new one is a copy of.
    Copied,
    /// The workflow of this row.
    Row(usize),
    /// Where the content of a resource comes from.
    Source,
    /// The agent driver that an account signs in to, or that a profile runs on.
    Driver,
    /// This one of the projects that an account is for.
    OnlyProject(usize),
    /// This one of the resources of a role.
    Resource(usize),
    /// The role of a profile.
    Role,
    /// The account of a profile.
    Account,
    /// The resource of this choice of a profile.
    Chosen(usize),
    /// The project that this choice of a profile is for.
    ChosenFor(usize),
    /// The profile that a project has for this.
    Profile(ProfileUse),
}

/// What a project names a profile for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileUse {
    Default,
    /// To review the work of another profile.
    Reviewer,
    Triage,
    /// This one of the profiles for a phase and a level of effort.
    Effort(usize),
    /// This one of the reviewers of pull requests.
    PullRequest(usize),
}

/// Makes the answer for a record that a command made or changed. It is stored
/// with the change.
pub type Render<'a, T> = &'a (dyn Fn(T) -> Result<String, Refusal> + Send + Sync);

/// Why a request was not done. Nothing has changed then.
#[derive(Debug)]
pub enum Refusal {
    NotFound,
    /// The key was used for another request.
    KeyReused,
    /// What is there now does not allow it, for this reason.
    Conflict(&'static str),
    /// The request names a record that does not fit, for this reason.
    Unfit(Named, &'static str),
    /// The record is not at the revision that the caller read.
    Changed {
        current: i64,
    },
    /// Nothing the caller did. Only the log says what it was.
    Failed(Box<dyn Error + Send + Sync>),
}

/// Refuse to change a record that is at `current` for a caller that read
/// `expected`.
pub const fn same_revision(expected: i64, current: i64) -> Result<(), Refusal> {
    if expected == current {
        Ok(())
    } else {
        Err(Refusal::Changed { current })
    }
}
