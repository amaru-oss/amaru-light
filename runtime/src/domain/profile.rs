//! Profiles: a role made concrete, with who does the work and with what.

use super::{Answer, Command, Render};
use chrono::{DateTime, Utc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub revision: i64,
    /// What the operator wrote, as JSON.
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A resource that a profile adds or turns off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub resource: String,
    /// The only project that this is for. None: every project.
    pub project: Option<String>,
}

/// What an operator writes about a profile, and the records that it names.
#[derive(Clone, Copy, Debug)]
pub struct ProfileText<'a> {
    pub json: &'a str,
    pub role: &'a str,
    pub driver: &'a str,
    /// One of the driver's accounts.
    pub account: Option<&'a str>,
    pub resources: &'a [Choice],
}

pub trait Profiles: Send + Sync {
    /// Up to `limit` profiles after the one with the id `after`, from the oldest
    /// on.
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Profile>>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Profile>;
    /// Returns the answer for `command`: again the first one when it was done
    /// before.
    fn create<'a>(
        &'a self,
        command: Command,
        text: ProfileText<'a>,
        answer: Render<'a, Profile>,
    ) -> Answer<'a, String>;
    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        text: ProfileText<'a>,
    ) -> Answer<'a, Profile>;
    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()>;
}
