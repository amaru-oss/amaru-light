use super::*;
use amaru_contracts::Schemas;
use std::collections::BTreeSet;

/// One step of each kind, with every field that the contract has for it.
fn whole() -> Value {
    serde_json::from_str(include_str!("whole.json")).unwrap()
}

fn follows_the_contract(document: &Value) {
    let schemas = Schemas::new().unwrap();
    let problems = schemas.check("WorkflowGraph.json", document).unwrap();
    assert!(problems.is_empty(), "{problems:?} in {document}");
}

#[test]
fn nothing_of_a_graph_is_lost() {
    let document = whole();
    follows_the_contract(&document);
    let (graph, issues) = read(document.clone()).unwrap();
    assert_eq!(issues, []);
    assert_eq!(write(&graph).unwrap(), document);
    let named: Vec<_> = graph.nodes.iter().map(|n| n.kind.named_agent()).collect();
    assert_eq!(named[0], Some("profile:0a1b"));
    assert_eq!(named[2], Some("profile:2c"));
    assert_eq!(graph.nodes[0].kind.max_visits(), Some(4));
}

/// The planner is the same code in both programs, so the same graph has the
/// same next steps.
#[test]
fn each_built_in_graph_means_the_same_in_the_contract() {
    let graphs = [
        builtin::default_graph(),
        builtin::adopt_graph(),
        builtin::analysis_graph(),
        builtin::review_graph(),
        builtin::backport_graph(),
        builtin::fix_build_graph(),
        builtin::report_build_graph(),
        builtin::report_and_fix_build_graph(),
    ];
    let built_in = built_in().unwrap();
    assert_eq!(built_in.len(), graphs.len());
    for (one, graph) in built_in.iter().zip(graphs) {
        let document: Value = serde_json::from_str(&one.graph).unwrap();
        follows_the_contract(&document);
        assert_eq!(read(document).unwrap(), (graph, Vec::new()), "{}", one.name);
    }
}

/// Projects name them, so an id stays with its workflow.
#[test]
fn a_built_in_workflow_keeps_its_id() {
    let built_in = built_in().unwrap();
    let ids: Vec<_> = built_in.iter().map(|b| (&b.id[24..], b.name)).collect();
    let expected = [
        ("0001", builtin::DEFAULT.1),
        ("0002", builtin::ADOPT.1),
        ("0003", builtin::ANALYSIS.1),
        ("0004", builtin::REVIEW.1),
        ("0005", builtin::BACKPORT.1),
        ("0006", builtin::FIX_BUILD.1),
        ("0007", builtin::REPORT_BUILD.1),
        ("0008", builtin::REPORT_AND_FIX_BUILD.1),
    ];
    assert_eq!(ids, expected);
    assert_eq!(built_in[0].id, default_id());
    let assigned: Vec<_> = built_in.iter().map(|b| b.checked.runs_on).collect();
    assert_eq!(assigned[0], Some(Item::Issue));
    assert_eq!(assigned[1], None, "a project cannot assign Adopt");
    assert_eq!(assigned[3], Some(Item::PullRequest));
}

#[test]
fn what_a_graph_cannot_hold_is_an_issue() {
    let mut document = whole();
    document["nodes"][1]["contract"]["objective"] = json!("Do it");
    follows_the_contract(&document);
    let of_build = |document| {
        let found = issues(document, &BTreeSet::new()).unwrap();
        let found = found
            .into_iter()
            .filter(|i| i.node.as_deref() == Some("build"));
        found.map(|i| i.message).collect::<BTreeSet<_>>()
    };
    let more = of_build(document);
    let new: Vec<_> = more.difference(&of_build(whole())).cloned().collect();
    assert_eq!(new.len(), 1, "{new:?}");
    assert!(new[0].contains("only a scope"), "{new:?}");
}

#[test]
fn a_long_message_fits_the_contract() {
    let mut document = whole();
    // The parser says the whole expression again.
    document["edges"][2]["cel"] = json!(format!("{}é(", "é ".repeat(1998)));
    follows_the_contract(&document);
    let issues = issues(document, &BTreeSet::new()).unwrap();
    let longest = issues.iter().map(|i| i.message.chars().count()).max();
    assert_eq!(longest, Some(MAX_MESSAGE));
}

/// The digest is what `sha256sum` says of the canonical form.
#[test]
fn a_digest_covers_the_whole_document() {
    let document = json!({ "b": 1.0, "a": ["é"] });
    let known = "sha256:cde3c54c1d323a37b399fbf0246d2a68a66d3f4c8b57844aaab17ee6cddfdc07";
    assert_eq!(digest(&document).unwrap(), known);
    assert_eq!(digest(&json!({ "a": ["é"], "b": 1 })).unwrap(), known);
    let mut moved = whole();
    moved["nodes"][0]["position"]["x"] = json!(2);
    assert_ne!(digest(&moved).unwrap(), digest(&whole()).unwrap());
}
