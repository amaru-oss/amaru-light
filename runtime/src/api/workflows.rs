//! Workflows, their versions, and the rows that choose one.
//!
//! The issues of a draft are found when it is read: what keeps it from running
//! can change without it, such as a profile that was deleted.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    answer::{broken, text, typed},
    auth::time,
    request::{invalid, named, number_in},
    stored,
};
use crate::{
    domain::{Check, Edit, Mappings, NewWorkflow, Refusal, Row, Version, Workflow},
    graph,
};
use amaru_contracts::types::{
    RuntimeCommand, RuntimeCreateWorkflow, RuntimeGraphIssues, RuntimeSaveDraft,
    RuntimeSetWorkflowMappings, RuntimeUpdateWorkflow, RuntimeValidateGraph, RuntimeWorkflow,
    RuntimeWorkflowList, RuntimeWorkflowMappings, RuntimeWorkflowVersion,
    RuntimeWorkflowVersionList,
};
use amaru_workflow::{model::Item, validate::Issue};
use axum::{
    Json,
    extract::{FromRequestParts, Path, State},
    http::{StatusCode, request::Parts},
    response::Response,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

/// The number of a version in the path, after the id of its workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbered(String, i64);

impl<S: Send + Sync> FromRequestParts<S> for Numbered {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let path = Path::<(String, i64)>::from_request_parts(parts, state).await;
        let path = path.ok().map(|Path(path)| path);
        let path = path.filter(|(id, _)| id.chars().all(|c| c.is_ascii_hexdigit()));
        path.map(|(id, version)| Self(id, version))
            .ok_or_else(|| Refusal::NotFound.into())
    }
}

fn shown(workflow: Workflow) -> RuntimeWorkflow {
    RuntimeWorkflow {
        id: workflow.id,
        project_id: workflow.project,
        name: workflow.name,
        description: Some(workflow.description).filter(|d| !d.is_empty()),
        builtin: workflow.builtin,
        archived: workflow.archived,
        revision: workflow.revision,
        published_version: workflow.published,
        draft_version: workflow.draft,
        created_at: time(workflow.created_at),
        updated_at: time(workflow.updated_at),
    }
}

/// The issues as the contract has them.
fn listed(issues: &[Issue]) -> Value {
    let issue = |issue: &Issue| {
        let mut shown = json!({ "message": issue.message });
        for (key, id) in [("nodeId", &issue.node), ("edgeId", &issue.edge)] {
            if let Some(id) = id {
                shown[key] = json!(id);
            }
        }
        shown
    };
    issues.iter().map(issue).collect()
}

/// Those of the profiles that `document` names that are there.
async fn there(api: &Api, document: &Value) -> Result<BTreeSet<String>, Refusal> {
    let mut there = BTreeSet::new();
    for id in graph::profiles(document) {
        match api.profiles.get(&id).await {
            Ok(_) => {
                there.insert(id);
            }
            Err(Refusal::NotFound) => {}
            Err(other) => return Err(other),
        }
    }
    Ok(there)
}

/// A version as it is now: what keeps a draft from running is looked up.
async fn looked_up(api: &Api, version: Version) -> Result<RuntimeWorkflowVersion, Refusal> {
    if version.published.is_some() {
        return version_shown(version, &BTreeSet::new());
    }
    let document = serde_json::from_str(&version.graph).map_err(broken)?;
    let there = there(api, &document).await?;
    version_shown(version, &there)
}

fn version_shown(
    version: Version,
    there: &BTreeSet<String>,
) -> Result<RuntimeWorkflowVersion, Refusal> {
    let document: Value = serde_json::from_str(&version.graph).map_err(broken)?;
    let issues = match version.published {
        Some(_) => Vec::new(),
        None => graph::issues(document.clone(), there)?,
    };
    let mut shown = json!({
        "workflowId": version.workflow,
        "version": version.version,
        "state": if version.published.is_some() { "published" } else { "draft" },
        "graph": document,
        "issues": listed(&issues),
    });
    if !version.note.is_empty() {
        shown["note"] = json!(version.note);
    }
    if let Some(published) = version.published {
        shown["publishedAt"] = json!(time(published.at));
        shown["digest"] = json!(published.digest);
    }
    typed(shown)
}

pub async fn list(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeWorkflowList>, Failure> {
    let found = api.workflows.list(page.after.as_deref(), page.look_up());
    let (workflows, next_cursor) = page.cut(found.await?, |workflow| &workflow.id);
    Ok(Json(RuntimeWorkflowList {
        items: workflows.into_iter().map(shown).collect(),
        next_cursor,
    }))
}

pub async fn get(
    State(api): State<Arc<Api>>,
    Id(id): Id,
) -> Result<Json<RuntimeWorkflow>, Failure> {
    Ok(Json(shown(api.workflows.get(&id).await?)))
}

pub async fn create(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCreateWorkflow>,
) -> Result<Response, Failure> {
    let command = body.command("createWorkflow")?;
    let given = body.value;
    let default = graph::default_id();
    let new = NewWorkflow {
        project: given.project_id.as_deref(),
        name: named(&given.name)?,
        description: given.description.as_deref().unwrap_or_default().trim(),
        copy_of: given.copy_from.as_deref().unwrap_or(&default),
    };
    let answer = |workflow| text(&shown(workflow));
    let created = api.workflows.create(command, new, &answer).await?;
    Ok(stored(StatusCode::CREATED, created))
}

pub async fn update(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeUpdateWorkflow>,
) -> Result<Json<RuntimeWorkflow>, Failure> {
    let given = body.value;
    let edit = Edit {
        name: given.name.as_deref().map(named).transpose()?,
        description: given.description.as_deref().map(str::trim),
        archived: given.archived,
    };
    let changed = api.workflows.update(&id, given.expected_revision, edit);
    Ok(Json(shown(changed.await?)))
}

pub async fn delete(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    Revision(expected): Revision,
) -> Result<StatusCode, Failure> {
    api.workflows.delete(&id, expected).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn versions(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    page: Page,
) -> Result<Json<RuntimeWorkflowVersionList>, Failure> {
    let found = api
        .workflows
        .versions(&id, number_in(&page)?, page.look_up());
    let found = found.await?.into_iter().map(|v| (v.version.to_string(), v));
    let (found, next_cursor) = page.cut(found.collect(), |(number, _)| number);
    let mut items = Vec::new();
    for (_, version) in found {
        items.push(looked_up(&api, version).await?);
    }
    Ok(Json(RuntimeWorkflowVersionList { items, next_cursor }))
}

pub async fn version(
    State(api): State<Arc<Api>>,
    Numbered(id, version): Numbered,
) -> Result<Json<RuntimeWorkflowVersion>, Failure> {
    let found = api.workflows.version(&id, version).await?;
    Ok(Json(looked_up(&api, found).await?))
}

pub async fn save_draft(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeSaveDraft>,
) -> Result<Json<RuntimeWorkflowVersion>, Failure> {
    let given = body.value;
    let note = given.note.as_deref().unwrap_or_default();
    let graph = text(&given.graph)?;
    let saved = api
        .workflows
        .save_draft(&id, given.expected_revision, &graph, note);
    Ok(Json(looked_up(&api, saved.await?).await?))
}

pub async fn publish(
    State(api): State<Arc<Api>>,
    Numbered(id, version): Numbered,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    let command = body.command("publishWorkflowVersion")?;
    let answer = |version| text(&version_shown(version, &BTreeSet::new())?);
    let check = Check {
        profiles: &graph::profiles_of,
        graph: &graph::check,
    };
    let published = api
        .workflows
        .publish(command, (&id, version), check, &answer);
    Ok(stored(StatusCode::OK, published.await?))
}

pub async fn validate(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeValidateGraph>,
) -> Result<Json<RuntimeGraphIssues>, Failure> {
    let document = serde_json::to_value(&body.value.graph).map_err(broken)?;
    let there = there(&api, &document).await?;
    let issues = graph::issues(document, &there)?;
    let shown = json!({ "valid": issues.is_empty(), "issues": listed(&issues) });
    Ok(Json(typed(shown)?))
}

fn rows_shown(mappings: &Mappings) -> Result<Json<RuntimeWorkflowMappings>, Refusal> {
    let row = |row: &Row| {
        let mut shown = json!({ "item": row.item, "workflowId": row.workflow });
        if let Some(label) = &row.label {
            shown["label"] = json!(label);
        }
        shown
    };
    let items: Value = mappings.rows.iter().map(row).collect();
    let shown = json!({ "revision": mappings.revision, "items": items });
    Ok(Json(typed(shown)?))
}

/// Refuse a row that never gets an item, as another one before it is for the
/// same. GitHub does not tell labels apart by their case.
fn is_repeated(rows: &[Row], at: usize) -> bool {
    let label = |row: &Row| row.label.as_ref().map(|label| label.to_lowercase());
    let same = |row: &Row| row.item == rows[at].item && label(row) == label(&rows[at]);
    rows[..at].iter().any(same)
}

pub async fn get_mappings(
    State(api): State<Arc<Api>>,
    Id(project): Id,
) -> Result<Json<RuntimeWorkflowMappings>, Failure> {
    Ok(rows_shown(&api.workflows.mappings(&project).await?)?)
}

pub async fn set_mappings(
    State(api): State<Arc<Api>>,
    Id(project): Id,
    body: Body<RuntimeSetWorkflowMappings>,
) -> Result<Json<RuntimeWorkflowMappings>, Failure> {
    let given = body.value;
    let mut rows = Vec::new();
    for (at, row) in given.items.into_iter().enumerate() {
        let label = row.label.map(|label| label.trim().to_owned());
        if label.as_ref().is_some_and(String::is_empty) {
            let problem = format!("pattern@/items/{at}/label");
            return Err(invalid("a label is not blank", &problem));
        }
        let item = row.item.map(|item| typed(json!(item))).transpose()?;
        rows.push(Row {
            item: item.unwrap_or(Item::Issue),
            label,
            workflow: row.workflow_id,
        });
        if is_repeated(&rows, at) {
            let message = "two rows are for the same items: the second one would get none";
            return Err(invalid(message, "uniqueItems@/items"));
        }
    }
    let set = api
        .workflows
        .set_mappings(&project, given.expected_revision, &rows);
    Ok(rows_shown(&set.await?)?)
}
