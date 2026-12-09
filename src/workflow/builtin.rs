//! The workflow a new database starts with: the daemon's own pipeline,
//! drawn as a graph so a project can copy it and change it.

use super::{
    model::{
        AgentStep, Contract, Edge, EdgeOn, Graph, Node, NodeKind, Position, SystemAction,
        SystemStep, TerminalResult, TerminalStep,
    },
    predicate::{Op, Predicate, Test},
};
use serde_json::json;

pub const DEFAULT_ID: &str = "default";
pub const DEFAULT_NAME: &str = "Default";
pub const DEFAULT_DESCRIPTION: &str = "Implement the issue, run the checks, open a pull request and follow its review: the pipeline Amaru runs without a workflow.";

pub const FIX_CI_ID: &str = "fix-ci";
pub const FIX_CI_NAME: &str = "Fix CI";
pub const FIX_CI_DESCRIPTION: &str = "Fix CI failures on a pull request: a single agent step that reads the failure logs, fixes the code and pushes.";

fn node(id: &str, name: &str, kind: NodeKind) -> Node {
    Node {
        id: id.into(),
        name: name.into(),
        description: String::new(),
        position: place(id),
        kind,
    }
}

const fn system(action: SystemAction, max_visits: Option<u32>) -> NodeKind {
    NodeKind::System(SystemStep { action, max_visits })
}

fn edge(from: &str, to: &str, when: Option<Predicate>) -> Edge {
    Edge {
        id: format!("{from}-{to}"),
        from: from.into(),
        to: to.into(),
        on: EdgeOn::Completed,
        when,
        label: String::new(),
    }
}

fn review_is(value: &str) -> Option<Predicate> {
    Some(Predicate::Test(Test {
        path: "await_review.result".into(),
        op: Op::Eq,
        value: json!(value),
    }))
}

fn implement() -> NodeKind {
    NodeKind::Agent(Box::new(AgentStep {
        contract: Contract {
            objective: "Implement the issue, with tests, so it can be merged.".into(),
            scope: "The change the issue asks for, and the code it needs to touch.".into(),
            criteria: vec![
                "The issue is resolved.".into(),
                "Tests cover the change and pass.".into(),
            ],
            artifacts: vec!["Commits on the ticket's branch.".into()],
            ..Contract::default()
        },
        ..AgentStep::default()
    }))
}

/// The steps after implementing, in order.
const fn pipeline() -> [(&'static str, &'static str, NodeKind); 6] {
    use SystemAction::{AddressReview, AwaitReview, Publish, RunChecks, SelfReview};
    [
        ("run_checks", "Run checks", system(RunChecks, None)),
        ("self_review", "Self review", system(SelfReview, None)),
        ("publish", "Publish", system(Publish, None)),
        ("await_review", "Await review", system(AwaitReview, None)),
        ("review_result", "Review result", NodeKind::Condition),
        (
            "address_review",
            "Address review",
            system(AddressReview, Some(50)),
        ),
    ]
}

/// Where the designer draws each step: the pipeline left to right, the
/// review's outcomes stacked after its condition.
fn place(id: &str) -> Position {
    let (x, y) = match id {
        "implement" => (0.0, 0.0),
        "run_checks" => (300.0, 0.0),
        "self_review" => (600.0, 0.0),
        "publish" => (900.0, 0.0),
        "await_review" => (1200.0, 0.0),
        "review_result" => (1500.0, 0.0),
        "merged" => (1800.0, -130.0),
        "closed" => (1800.0, 0.0),
        _ => (1800.0, 130.0),
    };
    Position { x, y }
}

fn nodes() -> Vec<Node> {
    let end = |result| NodeKind::Terminal(TerminalStep { result });
    let mut nodes = vec![node("implement", "Implement", implement())];
    for (id, name, kind) in pipeline() {
        nodes.push(node(id, name, kind));
    }
    nodes.push(node("merged", "Merged", end(TerminalResult::Success)));
    nodes.push(node("closed", "Closed", end(TerminalResult::Cancelled)));
    nodes
}

/// The built-in Default workflow.
pub fn default_graph() -> Graph {
    Graph {
        start: "implement".into(),
        nodes: nodes(),
        edges: edges(),
    }
}

fn fix_ci_agent() -> NodeKind {
    NodeKind::Agent(Box::new(AgentStep {
        contract: Contract {
            objective: "Fix the CI failures on this pull request.".into(),
            scope: "The failed CI checks and the code they test.".into(),
            context: "The pull request's CI is red. Read the failed check logs, \
                      identify the root cause and fix the code so CI passes."
                .into(),
            criteria: vec![
                "The CI failure is fixed.".into(),
                "The fix is minimal and correct.".into(),
            ],
            artifacts: vec!["Commits on the PR branch.".into()],
            ..Contract::default()
        },
        ..AgentStep::default()
    }))
}

fn fix_ci_node(id: &str, name: &str, kind: NodeKind, x: f64) -> Node {
    Node {
        id: id.into(),
        name: name.into(),
        description: String::new(),
        position: Position { x, y: 0.0 },
        kind,
    }
}

/// The built-in Fix CI workflow: a single agent step, then push.
pub fn fix_ci_graph() -> Graph {
    let end = NodeKind::Terminal(TerminalStep {
        result: TerminalResult::Success,
    });
    Graph {
        start: "fix".into(),
        nodes: vec![
            fix_ci_node("fix", "Fix", fix_ci_agent(), 0.0),
            fix_ci_node(
                "publish",
                "Publish",
                system(SystemAction::Publish, None),
                300.0,
            ),
            fix_ci_node("done", "Done", end, 600.0),
        ],
        edges: vec![edge("fix", "publish", None), edge("publish", "done", None)],
    }
}

fn edges() -> Vec<Edge> {
    let line = [
        ("implement", "run_checks"),
        ("run_checks", "self_review"),
        ("self_review", "publish"),
        ("publish", "await_review"),
        ("await_review", "review_result"),
    ];
    let mut edges: Vec<Edge> = line.iter().map(|(a, b)| edge(a, b, None)).collect();
    edges.extend([
        edge("review_result", "address_review", review_is("changes")),
        edge("review_result", "closed", review_is("closed")),
        edge("review_result", "merged", None),
        edge("address_review", "run_checks", None),
    ]);
    edges
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::validate::validate;

    #[test]
    fn the_default_workflow_is_valid() {
        assert_eq!(validate(&default_graph(), &|_| true), vec![]);
    }

    #[test]
    fn the_fix_ci_workflow_is_valid() {
        assert_eq!(validate(&fix_ci_graph(), &|_| true), vec![]);
    }
}
