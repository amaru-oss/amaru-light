//! Projects and the policy of this Runtime: records with a revision.

use super::{Answer, Command};
use chrono::{DateTime, Utc};

/// A project and how it is worked on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    /// `owner/name`.
    pub repository: String,
    pub revision: i64,
    /// JSON, as the operator gave it: what is absent has its default.
    pub settings: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The policy that holds for every project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub revision: i64,
    /// JSON, as the operator gave it.
    pub values: String,
}

/// Makes the answer for a new project.
pub type Render<'a> = &'a (dyn Fn(Project) -> Result<String, super::Refusal> + Send + Sync);

/// Keeps projects and the policy.
pub trait Projects: Send + Sync {
    /// Up to `limit` projects after the one with the id `after`, the oldest
    /// first.
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Project>>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Project>;
    /// Returns the answer for `command`: again the first one when it was done
    /// before.
    fn create<'a>(
        &'a self,
        command: Command,
        repository: &'a str,
        settings: &'a str,
        answer: Render<'a>,
    ) -> Answer<'a, String>;
    /// Change the project that is at the revision `expected`.
    fn update<'a>(&'a self, id: &'a str, expected: i64, settings: &'a str) -> Answer<'a, Project>;
    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()>;
    fn policy(&self) -> Answer<'_, Policy>;
    fn set_policy<'a>(&'a self, expected: i64, values: &'a str) -> Answer<'a, Policy>;
}
