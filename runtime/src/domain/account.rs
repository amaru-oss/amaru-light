//! Agent drivers, which are the agent CLIs as the operator set them up, and the
//! accounts that sign in to them.

use super::{Answer, Command, Render};
use chrono::{DateTime, Utc};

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
    /// How the last sign-in or sign-out left it. `None` when there was none, or
    /// it did not end well.
    pub signed_in: Option<bool>,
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
