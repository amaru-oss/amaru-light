//! Agent drivers, which are the agent CLIs as the operator set them up, and the
//! accounts that sign in to them.

use super::{Answer, Command, Render};
use chrono::{DateTime, Utc};

/// The facts of an agent CLI that decide what an operator can say about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cli {
    /// The word that the contract has for it.
    pub kind: &'static str,
    /// The command that starts it, unless the operator gives another one.
    pub command: &'static str,
    /// Whether it can talk to a model server of the operator.
    pub endpoint: bool,
}

/// Every agent CLI that Runtime knows.
pub const CLIS: [Cli; 4] = [
    Cli {
        kind: "claude_code",
        command: "claude",
        endpoint: false,
    },
    Cli {
        kind: "codex",
        command: "codex",
        endpoint: false,
    },
    Cli {
        kind: "bob",
        command: "bob",
        endpoint: false,
    },
    Cli {
        kind: "opencode",
        command: "opencode",
        endpoint: true,
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentDriver {
    pub id: String,
    /// No other driver has it, and it never changes.
    pub name: String,
    pub revision: i64,
    /// Which CLI it is, in the word of the contract.
    pub kind: String,
    /// What the operator set, as JSON.
    pub settings: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What an operator sets of a driver.
#[derive(Clone, Copy, Debug)]
pub struct DriverSettings<'a> {
    pub kind: &'a str,
    pub json: &'a str,
}

pub trait AgentDrivers: Send + Sync {
    /// Up to `limit` drivers after the one with the id `after`, from the oldest
    /// on.
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<AgentDriver>>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, AgentDriver>;
    /// Returns the answer for `command`: again the first one when it was done
    /// before.
    fn create<'a>(
        &'a self,
        command: Command,
        name: &'a str,
        settings: DriverSettings<'a>,
        answer: Render<'a, AgentDriver>,
    ) -> Answer<'a, String>;
    /// Refused when it makes the driver another CLI while it has accounts.
    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        settings: DriverSettings<'a>,
    ) -> Answer<'a, AgentDriver>;
    /// Refused while it has accounts.
    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub driver: String,
    pub name: String,
    /// The word that the contract has for how it signs in.
    pub method: String,
    /// The only projects that it is for. Empty: any project.
    pub projects: Vec<String>,
    pub revision: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug)]
pub struct NewAccount<'a> {
    pub driver: &'a str,
    pub name: &'a str,
    pub method: &'a str,
    /// Each once.
    pub projects: &'a [String],
}

/// A change of an account. What is `None` stays.
#[derive(Clone, Copy, Debug)]
pub struct AccountEdit<'a> {
    pub name: Option<&'a str>,
    pub projects: Option<&'a [String]>,
}

pub trait Accounts: Send + Sync {
    /// Up to `limit` accounts after the one with the id `after`, from the oldest
    /// on.
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Account>>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Account>;
    /// Returns as `AgentDrivers::create` does.
    fn create<'a>(
        &'a self,
        command: Command,
        new: NewAccount<'a>,
        answer: Render<'a, Account>,
    ) -> Answer<'a, String>;
    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        edit: AccountEdit<'a>,
    ) -> Answer<'a, Account>;
    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()>;
}
