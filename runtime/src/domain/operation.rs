//! Long actions on this machine, such as the install of an agent CLI: each is
//! one program that runs, and a record of how that went.

use super::{Answer, Command, Render, SecretName};
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;

/// What an operation does, and with that what its subject is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    /// To an agent driver.
    Install,
    /// To an agent driver.
    Uninstall,
    /// To an account.
    SignIn,
    /// To an account.
    SignOut,
}

/// The record that an operation is for.
#[derive(Clone, Copy, Debug)]
pub struct Subject<'a> {
    pub kind: OperationKind,
    pub id: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationState {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

/// Why an operation failed: a word for a program, and a sentence for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    /// A ULID.
    pub id: String,
    pub kind: OperationKind,
    pub state: OperationState,
    pub started_at: DateTime<Utc>,
    /// Not while it runs.
    pub ended_at: Option<DateTime<Utc>>,
    /// The last part of what the program said, without the secrets.
    pub output: String,
    pub reason: Option<Reason>,
    /// Whether its program takes a line now. Nobody can tell whether it waits
    /// for one.
    pub takes_input: bool,
}

/// How an operation ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub state: OperationState,
    pub output: String,
    pub reason: Option<Reason>,
}

/// The value of a variable of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Variable {
    Plain(String),
    /// The value of this secret.
    Secret(SecretName),
}

/// What a program gets from the operator while it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Nothing,
    Lines,
    /// One line that nobody may see, and then the end of the input.
    Secret,
}

/// What has to be true when a program has ended well.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    /// This command is there.
    Command(String),
    /// This command is not there any more.
    Gone(String),
    /// Someone is signed in.
    SignedIn {
        /// The command that tells it, and its arguments.
        line: Vec<String>,
        /// What it says in lower case when nobody is, although it ends well.
        /// `None` when its exit code tells.
        signed_out: Option<&'static str>,
    },
}

/// Where an agent CLI keeps the sign-in of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountFolder {
    pub account: String,
    /// The variable that names the folder to the CLI.
    pub variable: String,
    /// Variables that the CLI follows before that one.
    pub without: &'static [&'static str],
}

/// What an operation runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The command and its arguments.
    pub line: Vec<String>,
    /// On top of the variables of Runtime.
    pub variables: BTreeMap<String, Variable>,
    pub input: Input,
    pub folder: Option<AccountFolder>,
    pub proof: Option<Proof>,
}

/// What came of a command that starts an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begin {
    pub answer: String,
    /// The id of the operation to run now. `None` when the command was done
    /// before.
    pub new: Option<String>,
}

/// Runs operations.
pub trait Operations: Send + Sync {
    /// Start `program` for a record. Refused while another operation runs for
    /// it.
    fn start<'a>(
        &'a self,
        command: Command,
        of: Subject<'a>,
        program: Program,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, String>;
    /// With the output so far when it runs.
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Operation>;
    /// Ask an operation to stop. Refused when it has ended. The answer has it as
    /// it is before it stops.
    fn cancel<'a>(
        &'a self,
        command: Command,
        id: &'a str,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, String>;
    /// Give a line to the program of an operation. It is not stored. Refused
    /// when the program takes none.
    fn input<'a>(&'a self, id: &'a str, line: &'a str) -> Answer<'a, ()>;
    /// Whether the agent CLI says that someone is signed in. `program` has the
    /// question as its line.
    fn is_signed_in<'a>(
        &'a self,
        program: Program,
        signed_out: Option<&'static str>,
    ) -> Answer<'a, bool>;
    /// Say that an account is about to be deleted. If Runtime ends before
    /// `forget`, the next start does that.
    fn mark<'a>(&'a self, account: &'a str) -> Answer<'a, ()>;
    /// Say that an account stays after all.
    fn unmark<'a>(&'a self, account: &'a str) -> Answer<'a, ()>;
    /// Delete what an agent CLI keeps for an account, which is deleted.
    fn forget<'a>(&'a self, account: &'a str) -> Answer<'a, ()>;
}

/// Keeps the records of operations.
pub trait OperationRecords: Send + Sync {
    /// Store that an operation runs. Refused as `Operations::start` says.
    fn begin<'a>(
        &'a self,
        command: Command,
        of: Subject<'a>,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, Begin>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Operation>;
    /// Store that someone cancels an operation, which still runs.
    fn cancel<'a>(
        &'a self,
        command: Command,
        id: &'a str,
        answer: Render<'a, Operation>,
    ) -> Answer<'a, String>;
    /// Does nothing to an operation that has ended.
    fn end<'a>(&'a self, id: &'a str, outcome: Outcome) -> Answer<'a, ()>;
    /// End those that a stop of Runtime cut off, for `reason`. Returns how many.
    /// For the start, when nothing runs.
    fn end_all(&self, reason: Reason) -> Answer<'_, u64>;
}
