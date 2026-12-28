//! Whether a run can start at a step in the middle of the graph.
//!
//! A run that starts there has no record of the steps before it. That is
//! fine as long as nothing after it reads such a record: a condition would
//! take its default branch instead, and could pass by an approval.

use super::{
    model::{Edge, Graph, JoinPolicy, Node, NodeKind},
    validate::fork_region,
};
use std::collections::{HashMap, HashSet};

/// Whether a run that starts at `id` finds everything its steps read, and
/// every branch its joins wait for.
pub fn can_start_at(graph: &Graph, id: &str) -> bool {
    let after = reach(graph, id, None);
    graph.node(id).is_some()
        && !in_branch(graph, id)
        && graph
            .nodes
            .iter()
            .filter(|n| after.contains(n.id.as_str()))
            .all(|n| finds_what_it_reads(graph, id, n))
}

/// The steps a run can come to from `from`, itself included, without going
/// through `without`.
fn reach<'a>(graph: &'a Graph, from: &'a str, without: Option<&str>) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut open = vec![from];
    while let Some(id) = open.pop() {
        if Some(id) != without && seen.insert(id) {
            open.extend(graph.outgoing(id).map(|e| e.to.as_str()));
        }
    }
    seen
}

/// The steps a run can go through on its way to `id`.
pub fn before<'a>(graph: &'a Graph, id: &str) -> Vec<&'a Node> {
    let first = reach(graph, &graph.start, Some(id));
    graph
        .nodes
        .iter()
        .filter(|n| first.contains(n.id.as_str()) && leads_to(graph, &n.id, id))
        .collect()
}

/// Whether a run that is at `from` can come to `id` later.
pub fn leads_to(graph: &Graph, from: &str, id: &str) -> bool {
    reach(graph, from, None).contains(id)
}

/// Whether the step is on a parallel branch: its join would wait forever for
/// the others.
fn in_branch(graph: &Graph, id: &str) -> bool {
    graph
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Fork))
        .any(|f| fork_region(graph, &f.id).is_none_or(|(region, _)| region.contains(id)))
}

/// For each step, those that have run by the time a run comes to it, whichever
/// way it took. A join that waits for all branches has what ran on each of them.
pub fn always_before(graph: &Graph) -> HashMap<&str, HashSet<&str>> {
    let all: HashSet<&str> = graph.nodes.iter().map(|n| n.id.as_str()).collect();
    let mut before: HashMap<&str, HashSet<&str>> = all.iter().map(|&n| (n, all.clone())).collect();
    before.insert(&graph.start, HashSet::new());
    // Each round only takes steps away, so this ends.
    let mut changed = true;
    while changed {
        changed = false;
        for node in graph.nodes.iter().filter(|n| n.id != graph.start) {
            let now = came_from(graph, node, &before);
            if before.get(node.id.as_str()) != Some(&now) {
                before.insert(&node.id, now);
                changed = true;
            }
        }
    }
    before
}

/// What has run when a run comes to `node`, by what had run before the steps
/// that lead to it.
fn came_from<'a>(
    graph: &'a Graph,
    node: &Node,
    before: &HashMap<&'a str, HashSet<&'a str>>,
) -> HashSet<&'a str> {
    let ways = graph.edges.iter().filter(|e| e.to == node.id).map(|e| {
        let mut way = before.get(e.from.as_str()).cloned().unwrap_or_default();
        way.insert(&e.from);
        way
    });
    let meet = |a: HashSet<&'a str>, b: HashSet<&'a str>| match &node.kind {
        NodeKind::Join(j) if j.policy == JoinPolicy::All => a.union(&b).copied().collect(),
        _ => a.intersection(&b).copied().collect(),
    };
    ways.reduce(meet).unwrap_or_default()
}

/// Whether every step `node` reads from has run by the time a run that starts
/// at `start` comes to it.
fn finds_what_it_reads(graph: &Graph, start: &str, node: &Node) -> bool {
    let conditions: Vec<&Edge> = graph.outgoing(&node.id).collect();
    let reads = |other: &Node| {
        conditions.iter().any(|e| tests(e, &other.id)) || names(&node.kind, &other.id)
    };
    let opaque = conditions
        .iter()
        .filter_map(|e| e.cel.as_deref())
        .any(|cel| reads_any(graph, cel));
    !opaque
        && graph
            .nodes
            .iter()
            .filter(|other| reads(other))
            .all(|other| !reach(graph, start, Some(&other.id)).contains(node.id.as_str()))
}

/// Whether the expression reads `steps` without naming a step of it: it may
/// count on any.
fn reads_any(graph: &Graph, cel: &str) -> bool {
    let names_one = |rest: &str| {
        graph.nodes.iter().any(|n| {
            let id = &n.id;
            [format!("[\"{id}\"]"), format!("['{id}']")]
                .iter()
                .any(|key| rest.starts_with(key))
                || rest
                    .strip_prefix('.')
                    .and_then(|r| r.strip_prefix(id.as_str()))
                    .is_some_and(|r| !r.starts_with(in_name))
        })
    };
    cel.match_indices("steps")
        .any(|(at, word)| !names_one(&cel[at + word.len()..]))
}

/// Whether a character can be part of a CEL name.
const fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether the expression mentions `id` as a whole word.
fn mentions(cel: &str, id: &str) -> bool {
    cel.match_indices(id).any(|(at, word)| {
        !cel[..at].ends_with(in_name) && !cel[at + word.len()..].starts_with(in_name)
    })
}

/// Whether the edge's condition reads the step. A CEL expression that only
/// mentions its id counts too.
fn tests(edge: &Edge, id: &str) -> bool {
    let tested = edge.when.as_ref().is_some_and(|p| {
        p.tests()
            .iter()
            .any(|t| t.target().is_some_and(|(node, _)| node == id))
    });
    tested || edge.cel.as_ref().is_some_and(|cel| mentions(cel, id))
}

/// Whether the step's contract has a placeholder for an output of `id`.
fn names(kind: &NodeKind, id: &str) -> bool {
    let placeholder = format!("{{{{{id}.");
    let any = |list: &[String]| list.iter().any(|text| text.contains(&placeholder));
    match kind {
        NodeKind::Agent(a) => {
            let c = &a.contract;
            [&c.objective, &c.scope, &c.context]
                .iter()
                .any(|text| text.contains(&placeholder))
                || [
                    &c.constraints,
                    &c.artifacts,
                    &c.criteria,
                    &c.stop,
                    &c.handover,
                ]
                .iter()
                .any(|list| any(list))
        }
        NodeKind::System(s) => s.contract.as_ref().is_some_and(|c| {
            c.scope.contains(&placeholder) || any(&c.constraints) || any(&c.criteria)
        }),
        NodeKind::Plugin(p) => p.config.values().any(|text| text.contains(&placeholder)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::{adopt_graph, default_graph};
    use serde_json::{Value, json};

    fn graph(nodes: &Value, edges: &Value) -> Graph {
        serde_json::from_value(json!({ "start": "plan", "nodes": nodes, "edges": edges })).unwrap()
    }

    fn agent(id: &str, objective: &str) -> Value {
        json!({ "id": id, "name": id, "kind": "agent", "contract": { "objective": objective } })
    }

    fn checks() -> Value {
        json!({ "id": "checks", "name": "checks", "kind": "system", "action": "run_checks" })
    }

    fn edge(from: &str, to: &str, extra: &Value) -> Value {
        let mut edge = json!({ "id": format!("{from}-{to}"), "from": from, "to": to,
                               "on": "completed" });
        for (key, value) in extra.as_object().unwrap() {
            edge[key] = value.clone();
        }
        edge
    }

    /// plan -> checks -> which -> (ship | plan), the way to `ship` as given.
    fn conditional(condition: &Value) -> Graph {
        let which = json!({ "id": "which", "name": "which", "kind": "condition" });
        let nodes = json!([agent("plan", ""), checks(), which, agent("ship", "")]);
        let edges = json!([
            edge("plan", "checks", &json!({})),
            edge("checks", "which", &json!({})),
            edge("which", "ship", condition),
            edge("which", "plan", &json!({})),
        ]);
        graph(&nodes, &edges)
    }

    #[test]
    fn the_built_in_workflows_can_start_at_every_working_step() {
        for graph in [default_graph(), adopt_graph()] {
            for node in &graph.nodes {
                let works = matches!(node.kind, NodeKind::System(_));
                assert!(!works || can_start_at(&graph, &node.id), "{}", node.id);
            }
        }
        // The condition reads the review wait, which would not have run.
        assert!(!can_start_at(&default_graph(), "review_result"));
        assert!(!can_start_at(&default_graph(), "nowhere"));
    }

    #[test]
    fn a_condition_finds_only_what_runs_after_the_start() {
        let when = |path: &str| json!({ "when": { "test": { "path": path, "op": "exists" } } });
        let cel = |text: &str| json!({ "cel": text });
        for (condition, fine) in [
            (when("checks.passed"), true),
            (when("plan.risk"), false),
            (cel("checks.passed"), true),
            (cel("steps[\"plan\"].risk == \"low\""), false),
            (cel("steps.checks.passed"), true),
            (cel("checks.passed && checks.plans == 1"), true),
            (cel("steps.size() > 1"), false),
            (cel("checks.passed && steps.exists(s, s == \"x\")"), false),
        ] {
            let graph = conditional(&condition);
            assert_eq!(can_start_at(&graph, "checks"), fine, "{condition}");
            assert!(can_start_at(&graph, "plan") || !fine, "{condition}");
        }
    }

    #[test]
    fn a_contract_finds_only_what_runs_after_the_start() {
        for (objective, fine) in [("Review it", true), ("Review {{plan.files}}", false)] {
            let nodes = json!([agent("plan", ""), checks(), agent("review", objective)]);
            let edges = json!([
                edge("plan", "checks", &json!({})),
                edge("checks", "review", &json!({})),
            ]);
            assert_eq!(can_start_at(&graph(&nodes, &edges), "checks"), fine);
        }
    }

    #[test]
    fn a_parallel_branch_is_no_start() {
        let node = |id: &str, kind: &str| json!({ "id": id, "name": id, "kind": kind });
        let nodes = json!([
            node("plan", "fork"),
            checks(),
            agent("b", ""),
            node("both", "join"),
            agent("last", "")
        ]);
        let none = json!({});
        let edges = json!([
            edge("plan", "checks", &none),
            edge("plan", "b", &none),
            edge("checks", "both", &none),
            edge("b", "both", &none),
            edge("both", "last", &none),
        ]);
        let graph = graph(&nodes, &edges);
        assert!(!can_start_at(&graph, "checks"));
        assert!(can_start_at(&graph, "last"));
    }
}
