//! An Execution as it is kept, and what keeps it.

use super::{Ending, Execution, ExecutionState};
use crate::domain::{Answer, Command, Refusal, Render};
use amaru_workflow::model::Graph;
use chrono::{DateTime, Utc};

/// What an Execution starts with, and keeps.
#[derive(Clone, Copy, Debug)]
pub struct Pinned<'a> {
    pub project: &'a str,
    pub ticket: &'a str,
    pub workflow: &'a str,
    pub version: i64,
    /// JSON of the contract.
    pub graph: &'a str,
    pub graph_digest: &'a str,
    pub published_at: DateTime<Utc>,
    /// JSON, with every default.
    pub settings: &'a str,
    pub settings_digest: &'a str,
}

/// When something began and ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
}

/// What an Execution is, besides its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub id: String,
    pub project: String,
    pub ticket: String,
    pub workflow: String,
    pub version: i64,
    pub graph_digest: String,
    pub settings_digest: String,
    pub published_at: DateTime<Utc>,
    /// Goes up with each change.
    pub revision: i64,
    pub created_at: DateTime<Utc>,
    pub span: Span,
}

/// An Execution in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub header: Header,
    pub state: ExecutionState,
    pub ending: Option<Ending>,
}

/// An Execution as it is kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub header: Header,
    pub graph: String,
    pub execution: Execution,
    /// Of each attempt, in their order.
    pub spans: Vec<Span>,
}

/// Which Executions a list has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub project: Option<String>,
    pub ticket: Option<String>,
    /// All when it is empty.
    pub states: Vec<ExecutionState>,
}

/// Changes an Execution. After an error nothing is kept.
pub type Step<'a> = &'a (dyn Fn(&Graph, &mut Execution) -> Result<(), Refusal> + Send + Sync);

/// Reads the graph of a stored document.
pub type ReadGraph<'a> = &'a (dyn Fn(&str) -> Result<Graph, Refusal> + Send + Sync);

/// Keeps the Executions. A change and all that follows from it are kept
/// together, or not at all. Changes that arrive together are made one after
/// another.
pub trait Executions: Send + Sync {
    /// Start one, and return its id.
    fn start<'a>(&'a self, with: Pinned<'a>, read: ReadGraph<'a>) -> Answer<'a, String>;
    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Kept>;
    /// The newest first: at most `limit`, those before the one with the id
    /// `before`.
    fn list<'a>(
        &'a self,
        filter: &'a Filter,
        before: Option<&'a str>,
        limit: usize,
    ) -> Answer<'a, Vec<Listed>>;
    fn change<'a>(&'a self, id: &'a str, read: ReadGraph<'a>, step: Step<'a>) -> Answer<'a, Kept>;
    /// The same for a command of a person.
    fn command<'a>(
        &'a self,
        command: Command,
        id: &'a str,
        by: (ReadGraph<'a>, Step<'a>),
        answer: Render<'a, Kept>,
    ) -> Answer<'a, String>;
}
