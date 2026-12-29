//! A workflow graph as the contract has it, and what it means.
//!
//! What is stored, hashed and answered is always the document of the contract,
//! `WorkflowGraph.json`. The crate `amaru-workflow` has the same graph with a
//! few other names, and knows whether it can run and what comes next.

use crate::domain::{BuiltIn, Checked, Refusal};
use amaru_contracts::signature;
use amaru_workflow::{
    builtin,
    model::{Graph, Item},
    validate::{Issue, Known, validate},
};
use ring::digest::{SHA256, digest as hash};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

/// The fields that have another name in the contract, which is the second one.
const NAMES: [(&str, &str); 3] = [
    ("max_attempts", "maxAttempts"),
    ("timeout_minutes", "timeoutMinutes"),
    ("max_visits", "maxVisits"),
];
/// How `amaru-workflow` tells a profile from the name of an agent CLI, which the
/// contract does not have.
const PROFILE: &str = "profile:";
/// What the contract of a system step can say.
const SYSTEM_CONTRACT: [&str; 3] = ["scope", "constraints", "criteria"];
/// The longest message of an issue in the contract.
const MAX_MESSAGE: usize = 2000;

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> Refusal {
    Refusal::Failed(Box::new(error))
}

fn nodes(document: &mut Value) -> impl Iterator<Item = &mut Map<String, Value>> {
    let nodes = document["nodes"].as_array_mut().into_iter().flatten();
    nodes.filter_map(Value::as_object_mut)
}

/// Take what a system step cannot say out of its contract, and whether there was
/// any.
fn cut_contract(node: &mut Map<String, Value>) -> bool {
    let is_system = node["kind"] == "system";
    let contract = node.get_mut("contract").and_then(Value::as_object_mut);
    let Some(contract) = contract.filter(|_| is_system) else {
        return false;
    };
    let before = contract.len();
    contract.retain(|key, _| SYSTEM_CONTRACT.contains(&key.as_str()));
    contract.len() < before
}

/// Give the fields of a node the names that they have in `amaru-workflow`.
fn rename(node: &mut Map<String, Value>) {
    for (ours, theirs) in NAMES {
        if let Some(value) = node.remove(theirs) {
            node.insert(ours.to_owned(), value);
        }
    }
    if let Some(Value::String(id)) = node.remove("profileId") {
        node.insert("agent".to_owned(), format!("{PROFILE}{id}").into());
    }
}

/// The graph that `document` is, which has to follow the schema, and what the
/// schema allows and the graph cannot hold.
fn read(mut document: Value) -> Result<(Graph, Vec<Issue>), Refusal> {
    const CUT: &str = "The contract of a system step has only a scope, constraints and criteria.";
    let mut issues = Vec::new();
    if let Some(document) = document.as_object_mut() {
        document.remove("schemaVersion");
    }
    for node in nodes(&mut document) {
        rename(node);
        if cut_contract(node) {
            issues.push(Issue {
                node: node["id"].as_str().map(ToOwned::to_owned),
                edge: None,
                message: CUT.to_owned(),
            });
        }
    }
    let graph = serde_json::from_value(document).map_err(broken)?;
    Ok((graph, issues))
}

/// Leave out what is empty: the contract has no field for it.
fn without_empty(fields: &mut Map<String, Value>) {
    fields.retain(|_, value| {
        let inside = match &mut *value {
            Value::Array(list) => list.as_mut_slice(),
            one => std::slice::from_mut(one),
        };
        for fields in inside.iter_mut().filter_map(Value::as_object_mut) {
            without_empty(fields);
        }
        match value {
            Value::Null => false,
            Value::String(text) => !text.is_empty(),
            Value::Array(list) => !list.is_empty(),
            Value::Object(fields) => !fields.is_empty(),
            Value::Bool(_) | Value::Number(_) => true,
        }
    });
}

/// The document for `graph`. Its agents have to be profiles.
fn write(graph: &Graph) -> Result<Value, Refusal> {
    let mut document = serde_json::to_value(graph).map_err(broken)?;
    document["schemaVersion"] = json!(1);
    for node in nodes(&mut document) {
        without_empty(node);
        for (ours, theirs) in NAMES {
            if let Some(value) = node.remove(ours) {
                node.insert(theirs.to_owned(), value);
            }
        }
        if let Some(agent) = node.remove("agent") {
            let id = agent.as_str().and_then(|agent| agent.strip_prefix(PROFILE));
            let id = id.ok_or_else(|| Refusal::Failed(format!("{agent} is no profile").into()))?;
            node.insert("profileId".to_owned(), id.into());
        }
    }
    let edges = document["edges"].as_array_mut().into_iter().flatten();
    for edge in edges.filter_map(Value::as_object_mut) {
        // Not what is inside of a condition: a test can be for an empty text.
        edge.retain(|_, value| !value.is_null() && value != "");
    }
    Ok(document)
}

/// The ids of the profiles that `document` names.
pub fn profiles(document: &Value) -> BTreeSet<String> {
    let nodes = document["nodes"].as_array().into_iter().flatten();
    let ids = nodes.filter_map(|node| node["profileId"].as_str());
    ids.map(ToOwned::to_owned).collect()
}

/// The same for a stored graph.
pub fn profiles_of(graph: &str) -> Result<BTreeSet<String>, Refusal> {
    Ok(profiles(&serde_json::from_str(graph).map_err(broken)?))
}

/// The graph of a stored version that was published.
pub fn stored(graph: &str) -> Result<Graph, Refusal> {
    Ok(read(serde_json::from_str(graph).map_err(broken)?)?.0)
}

/// Everything that keeps `document` from running, when the profiles `there` are
/// all that it can name. It has to follow the schema.
pub fn issues(document: Value, there: &BTreeSet<String>) -> Result<Vec<Issue>, Refusal> {
    let (graph, mut issues) = read(document)?;
    let is_there = |agent: &str| {
        let id = agent.strip_prefix(PROFILE);
        id.is_some_and(|id| there.contains(id))
    };
    issues.extend(validate(&graph, &Known::agents(&is_there)));
    for issue in &mut issues {
        if let Some((end, _)) = issue.message.char_indices().nth(MAX_MESSAGE) {
            issue.message.truncate(end);
        }
    }
    Ok(issues)
}

/// SHA-256 of the canonical form (RFC 8785), as `Digest.json` has it.
fn digest(document: &Value) -> Result<String, Refusal> {
    let canonical = signature::canonical(document).map_err(broken)?;
    let hash = hash(&SHA256, &canonical);
    let hash: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("sha256:{hash}"))
}

/// Check a stored graph that is about to be published.
pub fn check(graph: &str, there: &BTreeSet<String>) -> Result<Checked, Refusal> {
    let document: Value = serde_json::from_str(graph).map_err(broken)?;
    if !issues(document.clone(), there)?.is_empty() {
        return Err(Refusal::Conflict(
            "this version cannot run: fix its issues first",
        ));
    }
    Ok(Checked {
        digest: digest(&document)?,
        runs_on: Some(Item::run_by(&read(document)?.0)),
    })
}

/// The number of the built-in workflow that new ones are a copy of.
const DEFAULT: usize = 1;

fn built_in_id(number: usize) -> String {
    format!("{number:028x}")
}

/// The id of the workflow that a new one is a copy of when nothing else is said.
pub fn default_id() -> String {
    built_in_id(DEFAULT)
}

/// The workflows that come with this build. The place in the list is the id of
/// one: add new ones at the end.
pub fn built_in() -> Result<Vec<BuiltIn>, Refusal> {
    let all = [
        (builtin::DEFAULT, builtin::default_graph()),
        (builtin::ADOPT, builtin::adopt_graph()),
        (builtin::ANALYSIS, builtin::analysis_graph()),
        (builtin::REVIEW, builtin::review_graph()),
        (builtin::BACKPORT, builtin::backport_graph()),
        (builtin::FIX_BUILD, builtin::fix_build_graph()),
        (builtin::REPORT_BUILD, builtin::report_build_graph()),
        (
            builtin::REPORT_AND_FIX_BUILD,
            builtin::report_and_fix_build_graph(),
        ),
    ];
    let all = all.into_iter().zip(DEFAULT..);
    let built_in = all.map(|(((id, name, description), graph), number)| {
        let graph = write(&graph)?.to_string();
        let mut checked = check(&graph, &BTreeSet::new())?;
        // It works on a pull request that is there already: no project gives it
        // an issue.
        checked.runs_on = checked.runs_on.filter(|_| id != builtin::ADOPT_ID);
        Ok(BuiltIn {
            id: built_in_id(number),
            name,
            description,
            graph,
            checked,
        })
    });
    built_in.collect()
}
