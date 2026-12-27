//! The workflows for a failed build of the base branch. Each starts with a
//! second try, and ends there when it passes.

use super::{edge, edges, node, nodes, system};
use crate::workflow::{
    model::{
        Edge, EdgeOn, Graph, Node, NodeKind, Position, SystemAction, TerminalResult, TerminalStep,
    },
    predicate::{Op, Predicate, Test},
};
use serde_json::json;

/// Not slugs, for the reason [`super::ANALYSIS_ID`] is not one.
pub const FIX_BUILD_ID: &str = "builtin_fix_build";
const FIX_BUILD_NAME: &str = "Fix build";
const FIX_BUILD_DESCRIPTION: &str = "Run the failed jobs once more. When they fail again, fix the build and open a pull request. An issue reports it only when Amaru cannot fix it.";
/// Its id, name and description.
pub const FIX_BUILD: (&str, &str, &str) = (FIX_BUILD_ID, FIX_BUILD_NAME, FIX_BUILD_DESCRIPTION);

pub const REPORT_BUILD_ID: &str = "builtin_report_build";
const REPORT_BUILD_NAME: &str = "Report build";
const REPORT_BUILD_DESCRIPTION: &str = "Run the failed jobs once more. When they fail again, open an issue with their logs. To have Amaru fix it from that issue, copy the workflow and give its report step a label that the project's intake takes.";
/// Its id, name and description.
pub const REPORT_BUILD: (&str, &str, &str) =
    (REPORT_BUILD_ID, REPORT_BUILD_NAME, REPORT_BUILD_DESCRIPTION);

pub const REPORT_AND_FIX_BUILD_ID: &str = "builtin_report_and_fix_build";
const REPORT_AND_FIX_BUILD_NAME: &str = "Report and fix build";
const REPORT_AND_FIX_BUILD_DESCRIPTION: &str = "Run the failed jobs once more. When they fail again, open an issue with their logs, then fix the build with a pull request that closes the issue.";
/// Its id, name and description.
pub const REPORT_AND_FIX_BUILD: (&str, &str, &str) = (
    REPORT_AND_FIX_BUILD_ID,
    REPORT_AND_FIX_BUILD_NAME,
    REPORT_AND_FIX_BUILD_DESCRIPTION,
);

const fn at(mut node: Node, x: f64, y: f64) -> Node {
    node.position = Position { x, y };
    node
}

fn done(id: &str, name: &str) -> Node {
    let result = TerminalResult::Success;
    node(id, name, NodeKind::Terminal(TerminalStep { result }))
}

/// The second try, and the end of the run when it passes.
fn retry() -> [Node; 3] {
    let retry = system(SystemAction::RetryBuild, None);
    [
        at(node("retry_build", "Retry build", retry), -900.0, 0.0),
        at(
            node("retry_result", "Retry result", NodeKind::Condition),
            -600.0,
            0.0,
        ),
        at(done("passed", "Passes again"), -300.0, -130.0),
    ]
}

/// The way from the second try to `next`, for a build that failed again.
fn retried(next: &str) -> [Edge; 3] {
    let passed = Predicate::Test(Test {
        path: "retry_build.passed".into(),
        op: Op::Eq,
        value: json!(true),
    });
    [
        edge("retry_build", "retry_result", None),
        edge("retry_result", "passed", Some(passed)),
        edge("retry_result", next, None),
    ]
}

fn report(x: f64, y: f64) -> Node {
    let report = system(SystemAction::ReportBuild, None);
    at(node("report_build", "Report build", report), x, y)
}

/// The pipeline of the Default workflow without its plan, after `first`.
fn fixing(first: impl IntoIterator<Item = Node>) -> (Vec<Node>, Vec<Edge>) {
    let steps = nodes().into_iter().filter(|n| n.id != "plan");
    let ways = edges().into_iter().filter(|e| e.from != "plan");
    (first.into_iter().chain(steps).collect(), ways.collect())
}

/// The built-in workflow for a broken build that no other is assigned to.
pub fn fix_build_graph() -> Graph {
    let (mut nodes, mut edges) = fixing(retry());
    nodes.extend([
        report(600.0, 260.0),
        at(done("reported", "Reported"), 900.0, 260.0),
    ]);
    edges.extend(retried("implement"));
    // What stops these two is what Amaru cannot fix.
    for from in ["implement", "run_checks"] {
        for (on, name) in [(EdgeOn::Blocked, "blocked"), (EdgeOn::Failed, "failed")] {
            edges.push(Edge {
                id: format!("{from}-{name}-report_build"),
                on,
                ..edge(from, "report_build", None)
            });
        }
    }
    edges.push(edge("report_build", "reported", None));
    Graph {
        start: "retry_build".into(),
        nodes,
        edges,
    }
}

pub fn report_build_graph() -> Graph {
    let mut nodes = Vec::from(retry());
    nodes.extend([
        report(-300.0, 0.0),
        at(done("reported", "Reported"), 0.0, 0.0),
    ]);
    let mut edges = Vec::from(retried("report_build"));
    edges.push(edge("report_build", "reported", None));
    Graph {
        start: "retry_build".into(),
        nodes,
        edges,
    }
}

pub fn report_and_fix_build_graph() -> Graph {
    let (mut nodes, mut edges) = fixing(retry());
    nodes.push(report(0.0, 0.0));
    edges.extend(retried("report_build"));
    edges.push(edge("report_build", "implement", None));
    Graph {
        start: "retry_build".into(),
        nodes,
        edges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{records::Item, validate::validate};

    #[test]
    fn the_workflows_for_builds_are_valid() {
        for graph in [
            fix_build_graph(),
            report_build_graph(),
            report_and_fix_build_graph(),
        ] {
            assert_eq!(validate(&graph, &|_| true), vec![]);
            assert_eq!(Item::run_by(&graph), Item::BrokenBuild);
        }
        assert_eq!(Item::run_by(&super::super::default_graph()), Item::Issue);
    }
}
