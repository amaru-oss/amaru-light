//! The workflow a new database starts with: the daemon's own pipeline,
//! drawn as a graph so a project can copy it and change it.

use super::model::{
    AgentStep, Contract, Edge, EdgeOn, Graph, Node, NodeKind, Position, SystemAction, SystemStep,
    TerminalResult, TerminalStep,
};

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
    NodeKind::System(SystemStep {
        action,
        max_visits,
        signals: Vec::new(),
    })
}

/// The review wait: hold until the pull request merges, closes or gets
/// feedback, then report which as `signal` for the condition that follows.
fn wait_for_review() -> NodeKind {
    NodeKind::System(SystemStep {
        action: SystemAction::WaitForSignal,
        max_visits: None,
        signals: [
            "MERGED",
            "CLOSED",
            "CHANGES_REQUESTED",
            "CI_FAILED",
            "CI_GREEN",
            "APPROVED",
            "PUSHED",
            "CONFLICTING",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect(),
    })
}

fn review_is(signal: &str) -> Option<String> {
    Some(format!("wait_for_signal.signal == \"{signal}\""))
}

fn edge(from: &str, to: &str, when: Option<String>) -> Edge {
    Edge {
        id: format!("{from}-{to}"),
        from: from.into(),
        to: to.into(),
        on: EdgeOn::Completed,
        when,
        compiled_when: None,
        label: String::new(),
    }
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
fn pipeline() -> [(&'static str, &'static str, NodeKind); 6] {
    use SystemAction::{AddressReview, Publish, RunChecks, SelfReview};
    [
        ("run_checks", "Run checks", system(RunChecks, None)),
        ("self_review", "Self review", system(SelfReview, None)),
        ("publish", "Publish", system(Publish, None)),
        ("wait_for_signal", "Wait for review", wait_for_review()),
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
        "wait_for_signal" => (1200.0, 0.0),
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
        ("publish", "wait_for_signal"),
        ("wait_for_signal", "review_result"),
    ];
    let mut edges: Vec<Edge> = line.iter().map(|(a, b)| edge(a, b, None)).collect();
    edges.extend([
        edge(
            "review_result",
            "address_review",
            review_is("CHANGES_REQUESTED"),
        ),
        edge("review_result", "closed", review_is("CLOSED")),
        edge("review_result", "merged", None),
        edge("address_review", "run_checks", None),
    ]);
    edges
}

pub const ADOPT_ID: &str = "adopt";
pub const ADOPT_NAME: &str = "Adopt";
pub const ADOPT_DESCRIPTION: &str = "Take ownership of an existing pull request and shepherd it through checks and review to merge.";

/// Where the designer draws each step of the adopt workflow.
fn adopt_place(id: &str) -> Position {
    let (x, y) = match id {
        "run_checks" => (0.0, 0.0),
        "publish" => (300.0, 0.0),
        "wait_for_signal" => (600.0, 0.0),
        "review_result" => (900.0, 0.0),
        "merged" => (1200.0, -130.0),
        "closed" => (1200.0, 0.0),
        _ => (1200.0, 130.0),
    };
    Position { x, y }
}

fn adopt_node(id: &str, name: &str, kind: NodeKind) -> Node {
    Node {
        id: id.into(),
        name: name.into(),
        description: String::new(),
        position: adopt_place(id),
        kind,
    }
}

/// The built-in Adopt workflow: checks, publish, review loop — no implement step.
pub fn adopt_graph() -> Graph {
    Graph {
        start: "run_checks".into(),
        nodes: adopt_nodes(),
        edges: adopt_edges(),
    }
}

fn adopt_nodes() -> Vec<Node> {
    use SystemAction::{AddressReview, Publish, RunChecks};
    let end = |result| NodeKind::Terminal(TerminalStep { result });
    vec![
        adopt_node("run_checks", "Run checks", system(RunChecks, None)),
        adopt_node("publish", "Publish", system(Publish, None)),
        adopt_node("wait_for_signal", "Wait for review", wait_for_review()),
        adopt_node("review_result", "Review result", NodeKind::Condition),
        adopt_node(
            "address_review",
            "Address review",
            system(AddressReview, Some(50)),
        ),
        adopt_node("merged", "Merged", end(TerminalResult::Success)),
        adopt_node("closed", "Closed", end(TerminalResult::Cancelled)),
    ]
}

fn adopt_edges() -> Vec<Edge> {
    vec![
        edge("run_checks", "publish", None),
        edge("publish", "wait_for_signal", None),
        edge("wait_for_signal", "review_result", None),
        edge(
            "review_result",
            "address_review",
            review_is("CHANGES_REQUESTED"),
        ),
        edge("review_result", "closed", review_is("CLOSED")),
        edge("review_result", "merged", None),
        edge("address_review", "run_checks", None),
    ]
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
    fn the_adopt_workflow_is_valid() {
        assert_eq!(validate(&adopt_graph(), &|_| true), vec![]);
    }
}
