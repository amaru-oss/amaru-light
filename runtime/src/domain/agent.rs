//! Resources and roles: what an agent knows, and what it is responsible for.

use super::{Answer, Command, Named, Refusal, Render};
use chrono::{DateTime, Utc};

/// A skill, a set of instructions, a playbook or a knowledge base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub id: String,
    /// The word that the contract has for it. It never changes.
    pub kind: String,
    pub name: String,
    pub description: String,
    pub revision: i64,
    pub current: ResourceVersion,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Refuse a source for a resource that is not a knowledge base.
pub fn check_source(kind: &str, source: Option<&str>) -> Result<(), Refusal> {
    if source.is_some() && kind != "knowledge" {
        let why = "only a knowledge base has a source";
        return Err(Refusal::Unfit(Named::Source, why));
    }
    Ok(())
}

/// A saved content of a resource. It never changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceVersion {
    pub version: i64,
    pub content: String,
    /// Where a knowledge base comes from. Other kinds have none.
    pub source: Option<String>,
    /// What changed.
    pub note: Option<String>,
    pub digest: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug)]
pub struct NewResource<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub description: &'a str,
    pub content: &'a str,
    pub source: Option<&'a str>,
}

/// A change of a resource. What is `None` stays.
#[derive(Clone, Copy, Debug)]
pub struct ResourceEdit<'a> {
    pub name: Option<&'a str>,
    pub description: Option<&'a str>,
    pub content: &'a str,
    pub source: Option<Option<&'a str>>,
    pub note: Option<&'a str>,
}

pub trait Resources: Send + Sync {
    /// Up to `limit` resources after the one with the id `after`, from the
    /// oldest on.
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Resource>>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Resource>;
    /// Returns the answer for `command`: again the first one when it was done
    /// before.
    fn create<'a>(
        &'a self,
        command: Command,
        new: NewResource<'a>,
        answer: Render<'a, Resource>,
    ) -> Answer<'a, String>;
    /// Another content or source makes a new version.
    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        edit: ResourceEdit<'a>,
    ) -> Answer<'a, Resource>;
    /// Refused while a role has it.
    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()>;
    /// Up to `limit` versions of a resource below `before`, the newest first.
    fn versions<'a>(
        &'a self,
        id: &'a str,
        before: Option<i64>,
        limit: usize,
    ) -> Answer<'a, Vec<ResourceVersion>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub id: String,
    /// One that Runtime starts with. It can change, and stays.
    pub builtin: bool,
    pub revision: i64,
    /// What the operator wrote, as JSON.
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What an operator writes about a role.
#[derive(Clone, Copy, Debug)]
pub struct RoleText<'a> {
    pub json: &'a str,
    /// The ids of the resources that it names, each once.
    pub resources: &'a [String],
}

pub trait Roles: Send + Sync {
    /// Up to `limit` roles after the one with the id `after`: the built-in ones,
    /// then the others from the oldest on.
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Role>>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Role>;
    /// Returns as `Resources::create` does.
    fn create<'a>(
        &'a self,
        command: Command,
        text: RoleText<'a>,
        answer: Render<'a, Role>,
    ) -> Answer<'a, String>;
    fn update<'a>(&'a self, id: &'a str, expected: i64, text: RoleText<'a>) -> Answer<'a, Role>;
    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()>;
}
