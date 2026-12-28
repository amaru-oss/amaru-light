//! Workflows, versions, runs and interventions as the store keeps them.

use super::{
    model::Graph,
    plan::{Outcome, RunStatus, Step, StepStatus},
    validate::Issue,
};
use crate::{
    agents::MAX_NAME,
    ticket::{Goal, Kind, Ticket},
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What an operator writes about a workflow.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct WorkflowSpec {
    pub name: String,
    pub description: String,
}

impl WorkflowSpec {
    pub fn clean(mut self) -> Result<Self> {
        self.name = self.name.trim().to_owned();
        self.description = self.description.trim().to_owned();
        if self.name.is_empty() {
            bail!("name the workflow");
        }
        if self.name.chars().count() > MAX_NAME {
            bail!("a workflow name has at most {MAX_NAME} characters");
        }
        if self.description.len() > 4096 {
            bail!("the description is too long");
        }
        Ok(self)
    }
}

/// A workflow with where its versions stand.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Workflow {
    pub id: String,
    /// The project it belongs to; empty when every project may use it.
    pub repo: String,
    pub name: String,
    pub description: String,
    pub builtin: bool,
    pub archived: bool,
    /// The newest published version, which new runs use.
    pub published: Option<i64>,
    /// The items that a project may assign it, for that version. None for the
    /// built-in Adopt, which runs only on the pull requests that Amaru adopts.
    pub item: Option<Item>,
    /// The version being edited, if any.
    pub draft: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
}

/// One version of a workflow's graph.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Version {
    pub workflow_id: String,
    pub version: i64,
    pub graph: Graph,
    /// What keeps it from being published; empty when it can run.
    pub issues: Vec<Issue>,
    pub note: String,
    pub created_at: String,
    pub updated_at: String,
    /// When it was frozen; a draft has none.
    pub published_at: Option<String>,
}

/// What the intake hands over, as the assignment tells items apart.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    /// An issue to work on, whatever tracker holds it.
    Issue,
    /// A pull request to review. One that Amaru adopts is not assigned: it
    /// runs the built-in Adopt workflow.
    PullRequest,
    /// A merged pull request to put on another branch.
    Backport,
    /// A failed build of the base branch. Its rows go by the name of the CI
    /// workflow instead of a label.
    BrokenBuild,
}

impl Item {
    pub fn of(ticket: &Ticket) -> Self {
        match ticket.goal() {
            _ if ticket.kind == Kind::Build => Self::BrokenBuild,
            Goal::Review => Self::PullRequest,
            Goal::Backport => Self::Backport,
            Goal::Implement | Goal::Analyze => Self::Issue,
        }
    }

    /// What a workflow runs on.
    pub fn run_by(graph: &Graph) -> Self {
        if graph.runs_on_builds() {
            Self::BrokenBuild
        } else if graph.only_reviews() {
            Self::PullRequest
        } else if graph.backports() {
            Self::Backport
        } else {
            Self::Issue
        }
    }
}

/// A row of a project's assignment: which workflow runs its items of one type
/// that have a label. The rows are in the order they are tried in. One with an
/// empty label is for the items that no other row takes.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub item: Item,
    #[serde(default)]
    pub label: String,
    pub workflow_id: String,
}

impl Mapping {
    pub fn is_for(&self, item: Item, label: &str) -> bool {
        self.item == item && self.label.eq_ignore_ascii_case(label)
    }

    /// Whether the row takes an `item` with these labels.
    pub fn matches(&self, item: Item, labels: &[String]) -> bool {
        self.is_for(item, "") || labels.iter().any(|l| self.is_for(item, l))
    }
}

/// One run of a workflow on a ticket.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Run {
    pub id: i64,
    pub ticket_id: i64,
    pub repo: String,
    pub number: u64,
    /// How the page names what the ticket works on (`Ticket::reference`).
    pub reference: String,
    pub title: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub version: i64,
    pub status: RunStatus,
    pub error: Option<String>,
    pub started_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
    /// The node of its latest step, if it has one.
    pub current: Option<String>,
    /// Whether a request of the run waits for a person.
    pub waiting: bool,
}

/// A step of a run as stored.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct StepRun {
    pub id: i64,
    pub run_id: i64,
    pub node: String,
    pub visit: u32,
    pub attempt: u32,
    pub status: StepStatus,
    pub outcome: Option<Outcome>,
    pub from_step: Option<i64>,
    /// The agent that worked on it, for agent steps.
    pub agent: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

impl StepRun {
    /// The step as the planner sees it.
    pub fn plan(&self) -> Step {
        Step {
            id: self.id,
            node: self.node.clone(),
            visit: self.visit,
            attempt: self.attempt,
            status: self.status,
            outcome: self.outcome.clone(),
            from_step: self.from_step,
        }
    }
}

/// What a person is asked.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InterventionKind {
    /// Approve or reject a human step.
    Approval,
    /// Fill in a human step's form.
    Input,
    /// Answer an agent's essential questions.
    Question,
    /// A step is blocked or failed: unblock it to try again.
    Unblock,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InterventionStatus {
    Open,
    Answered,
    Cancelled,
}

/// A request for a person, and their answer.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Intervention {
    pub id: i64,
    pub run_id: i64,
    pub step_id: i64,
    pub ticket_id: i64,
    pub repo: String,
    pub number: u64,
    pub node: String,
    pub kind: InterventionKind,
    /// The prompt, the form fields or the questions.
    pub request: Value,
    pub status: InterventionStatus,
    pub response: Option<Value>,
    pub responded_by: Option<String>,
    pub created_at: String,
    pub responded_at: Option<String>,
}

impl Intervention {
    /// Why the run waits for a person: the ticket's reason when it is blocked
    /// for this request, which Amaru's comment says. In the indicative: the
    /// prompt guard reads that comment on a pull request, and takes an
    /// instruction for an injection (`block_comment` in
    /// `src/lifecycle/mod.rs`).
    pub fn reason(&self) -> String {
        let text = |key: &str| {
            self.request[key]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        match self.kind {
            InterventionKind::Approval => format!(
                "the workflow waits for an approval: {} It is approved or rejected on the web \
                 page: guidance, comments and unblocking do not answer it.",
                sentence(&text("prompt"))
            ),
            InterventionKind::Input if self.has_required() => format!(
                "the workflow waits for input: {} The form is filled in on the web page: \
                 guidance, comments and unblocking do not answer it.",
                sentence(&text("prompt"))
            ),
            InterventionKind::Input => format!("the workflow waits for input: {}", text("prompt")),
            InterventionKind::Question => {
                let questions: Vec<&str> = self.request["questions"]
                    .as_array()
                    .map(|q| q.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                format!("waiting for an answer: {}", questions.join(" "))
            }
            InterventionKind::Unblock => text("reason"),
        }
    }

    /// Whether its form has a field that must be filled in.
    pub fn has_required(&self) -> bool {
        self.request["fields"]
            .as_array()
            .is_some_and(|f| f.iter().any(|f| f["required"].as_bool() == Some(true)))
    }
}

/// `text` ending as a sentence does, for another one to follow.
fn sentence(text: &str) -> String {
    if text.ends_with(['.', '?', '!']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::builtin;

    #[test]
    fn each_built_in_workflow_runs_on_its_items() {
        for (graph, item) in [
            (builtin::default_graph(), Item::Issue),
            (builtin::analysis_graph(), Item::Issue),
            (builtin::review_graph(), Item::PullRequest),
            (builtin::backport_graph(), Item::Backport),
            (builtin::fix_build_graph(), Item::BrokenBuild),
            (builtin::report_build_graph(), Item::BrokenBuild),
            (builtin::report_and_fix_build_graph(), Item::BrokenBuild),
        ] {
            assert_eq!(Item::run_by(&graph), item);
        }
    }
}
