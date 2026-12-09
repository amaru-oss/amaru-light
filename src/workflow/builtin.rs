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

// --- Backport workflow ---

pub const BACKPORT_ID: &str = "backport";
pub const BACKPORT_NAME: &str = "Backport";
pub const BACKPORT_DESCRIPTION: &str = "Cherry-pick a merged PR onto a maintenance branch, with quality gates when adaptation is needed.";

fn backport_place(id: &str) -> Position {
    let (x, y) = match id {
        "needs_adaptation" => (300.0, 0.0),
        "implement" => (600.0, 130.0),
        "run_checks" => (900.0, 0.0),
        "self_review" => (1200.0, 0.0),
        "publish" => (1500.0, 0.0),
        "await_review" => (1800.0, 0.0),
        "review_result" => (2100.0, 0.0),
        "merged" => (2400.0, -130.0),
        "closed" => (2400.0, 0.0),
        "address_review" => (2400.0, 130.0),
        _ => (0.0, 0.0),
    };
    Position { x, y }
}

fn backport_node(id: &str, name: &str, kind: NodeKind) -> Node {
    Node {
        id: id.into(),
        name: name.into(),
        description: String::new(),
        position: backport_place(id),
        kind,
    }
}

fn backport_implement() -> NodeKind {
    NodeKind::Agent(Box::new(AgentStep {
        contract: Contract {
            objective: "Resolve the cherry-pick conflicts and adapt the change for this branch."
                .into(),
            scope: "The conflicts from the cherry-pick and the differences between the source and target branches.".into(),
            context: "A cherry-pick of the source PR's commits had conflicts. Resolve them so the change applies to this branch.".into(),
            criteria: vec![
                "All cherry-pick conflicts are resolved.".into(),
                "The change compiles and tests pass.".into(),
            ],
            artifacts: vec!["Commits on the ticket's branch.".into()],
            ..Contract::default()
        },
        ..AgentStep::default()
    }))
}

fn cherry_pick_has_conflicts() -> Option<Predicate> {
    Some(Predicate::Test(Test {
        path: "cherry_pick.has_conflicts".into(),
        op: Op::Eq,
        value: json!(true),
    }))
}

fn backport_nodes() -> Vec<Node> {
    use SystemAction::{AddressReview, AwaitReview, CherryPick, Publish, RunChecks, SelfReview};
    let end = |result| NodeKind::Terminal(TerminalStep { result });
    vec![
        backport_node("cherry_pick", "Cherry-pick", system(CherryPick, None)),
        backport_node("needs_adaptation", "Needs adaptation?", NodeKind::Condition),
        backport_node("implement", "Resolve conflicts", backport_implement()),
        backport_node("run_checks", "Run checks", system(RunChecks, None)),
        backport_node("self_review", "Self review", system(SelfReview, None)),
        backport_node("publish", "Publish", system(Publish, None)),
        backport_node("await_review", "Await review", system(AwaitReview, None)),
        backport_node("review_result", "Review result", NodeKind::Condition),
        backport_node(
            "address_review",
            "Address review",
            system(AddressReview, Some(50)),
        ),
        backport_node("merged", "Merged", end(TerminalResult::Success)),
        backport_node("closed", "Closed", end(TerminalResult::Cancelled)),
    ]
}

fn backport_edges() -> Vec<Edge> {
    vec![
        edge("cherry_pick", "needs_adaptation", None),
        edge("needs_adaptation", "implement", cherry_pick_has_conflicts()),
        edge("needs_adaptation", "run_checks", None),
        edge("implement", "run_checks", None),
        edge("run_checks", "self_review", None),
        edge("self_review", "publish", None),
        edge("publish", "await_review", None),
        edge("await_review", "review_result", None),
        edge("review_result", "address_review", review_is("changes")),
        edge("review_result", "closed", review_is("closed")),
        edge("review_result", "merged", None),
        edge("address_review", "run_checks", None),
    ]
}

/// The built-in Backport workflow.
pub fn backport_graph() -> Graph {
    Graph {
        start: "cherry_pick".into(),
        nodes: backport_nodes(),
        edges: backport_edges(),
    }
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
    fn the_backport_workflow_is_valid() {
        assert_eq!(validate(&backport_graph(), &|_| true), vec![]);
    }
}
