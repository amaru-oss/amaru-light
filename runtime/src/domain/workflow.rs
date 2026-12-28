//! Workflows: their versions, and which one a project gives an item.
//!
//! What a graph is and means is the crate `amaru-workflow`. Here it is the JSON
//! of the contract, as someone saved it.

use super::{Answer, Command, Refusal, Render};
use amaru_workflow::model::Item;
use chrono::{DateTime, Utc};
use std::{collections::BTreeSet, fmt};

/// A workflow, with where its versions stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workflow {
    pub id: String,
    /// The project it belongs to; none when every project may use it.
    pub project: Option<String>,
    pub name: String,
    pub description: String,
    /// It comes with Runtime, and only a new Runtime changes it.
    pub builtin: bool,
    /// Nobody assigns it any more. Its versions stay.
    pub archived: bool,
    /// Counts the changes of the workflow and of its versions.
    pub revision: i64,
    /// The newest published version, and what it runs on: nothing that a project
    /// assigns for the workflow that adopts pull requests.
    pub published: Option<i64>,
    pub runs_on: Option<Item>,
    /// The version that is being edited.
    pub draft: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One version of the graph of a workflow. A published one never changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub workflow: String,
    pub version: i64,
    /// JSON that follows `WorkflowGraph.json`.
    pub graph: String,
    pub note: String,
    pub published: Option<Published>,
}

/// What is known of a version since it was published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub at: DateTime<Utc>,
    /// Of the graph, for an Execution to name what it ran.
    pub digest: String,
}

/// What publishing finds out about a graph that can run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub digest: String,
    pub runs_on: Option<Item>,
}

/// A workflow that comes with Runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltIn {
    /// The same in every Runtime, and before every id that one makes.
    pub id: String,
    pub name: &'static str,
    pub description: &'static str,
    pub graph: String,
    pub checked: Checked,
}

/// A workflow to make.
#[derive(Clone, Copy, Debug)]
pub struct NewWorkflow<'a> {
    pub project: Option<&'a str>,
    pub name: &'a str,
    pub description: &'a str,
    /// The workflow that its first draft is a copy of.
    pub copy_of: &'a str,
}

/// What to change about a workflow: nothing where there is nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Edit<'a> {
    pub name: Option<&'a str>,
    pub description: Option<&'a str>,
    pub archived: Option<bool>,
}

/// A row of a project: this workflow runs its items of one kind with this label.
/// One without a label is for those that no other row takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub item: Item,
    pub label: Option<String>,
    pub workflow: String,
}

/// The rows of a project, in the order they are tried in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mappings {
    pub revision: i64,
    pub rows: Vec<Row>,
}

impl Workflow {
    /// Why a row of `project` for `item` cannot have this workflow.
    pub fn refuses(&self, project: &str, item: Item) -> Option<&'static str> {
        if self.project.as_deref().is_some_and(|own| own != project) {
            Some("this workflow belongs to another project")
        } else if self.archived {
            Some("this workflow is archived")
        } else if self.published.is_none() {
            Some("this workflow has no published version")
        } else if self.runs_on.is_none() {
            Some("this workflow runs only on the pull requests that Amaru adopts")
        } else {
            let fits = self.runs_on == Some(item);
            (!fits).then(|| item.unsuited())
        }
    }
}

type NamedIn = dyn Fn(&str) -> Result<BTreeSet<String>, Refusal> + Send + Sync;
type CanRun = dyn Fn(&str, &BTreeSet<String>) -> Result<Checked, Refusal> + Send + Sync;

/// Checks a graph that is about to be published.
#[derive(Clone, Copy)]
pub struct Check<'a> {
    /// The ids of the profiles that a graph names.
    pub profiles: &'a NamedIn,
    /// Checks a graph, given those of its profiles that are there.
    pub graph: &'a CanRun,
}

impl fmt::Debug for Check<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Check").finish_non_exhaustive()
    }
}

/// Keeps workflows, their versions and the rows of the projects.
pub trait Workflows: Send + Sync {
    /// Up to `limit` workflows after the one with the id `after`: the built-in
    /// ones, then the others from the oldest on.
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Workflow>>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Workflow>;
    /// Make a workflow with a first draft. Returns the answer for `command`:
    /// again the first one when it was done before.
    fn create<'a>(
        &'a self,
        command: Command,
        new: NewWorkflow<'a>,
        answer: Render<'a, Workflow>,
    ) -> Answer<'a, String>;
    fn update<'a>(&'a self, id: &'a str, expected: i64, edit: Edit<'a>) -> Answer<'a, Workflow>;
    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()>;
    /// Up to `limit` versions of a workflow below `before`, the newest first.
    fn versions<'a>(
        &'a self,
        id: &'a str,
        before: Option<i64>,
        limit: usize,
    ) -> Answer<'a, Vec<Version>>;
    fn version<'a>(&'a self, id: &'a str, version: i64) -> Answer<'a, Version>;
    /// Make `graph` the draft of the workflow that is at the revision
    /// `expected`: in place of the one it has, or as a new version.
    fn save_draft<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        graph: &'a str,
        note: &'a str,
    ) -> Answer<'a, Version>;
    /// Freeze the draft `of` a workflow, by its number, that passes `check`. Returns as `create` does.
    fn publish<'a>(
        &'a self,
        command: Command,
        of: (&'a str, i64),
        check: Check<'a>,
        answer: Render<'a, Version>,
    ) -> Answer<'a, String>;
    fn mappings<'a>(&'a self, project: &'a str) -> Answer<'a, Mappings>;
    /// Make `rows` the rows of a project, in place of all it has.
    fn set_mappings<'a>(
        &'a self,
        project: &'a str,
        expected: i64,
        rows: &'a [Row],
    ) -> Answer<'a, Mappings>;
}
