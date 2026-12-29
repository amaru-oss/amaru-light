//! Skills, instructions, playbooks and knowledge bases, with their versions.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    answer::{text, typed},
    auth::time,
    request::{invalid, named, number_in},
    stored,
};
use crate::domain::{NewResource, Refusal, Resource, ResourceEdit, ResourceVersion};
use amaru_contracts::types::{
    RuntimeCreateResource, RuntimeResource, RuntimeResourceList, RuntimeResourceVersion,
    RuntimeResourceVersionList, RuntimeUpdateResource,
};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde_json::json;
use std::{
    path::{Component, Path},
    sync::Arc,
};

fn shown(resource: Resource) -> Result<RuntimeResource, Refusal> {
    let mut shown = json!({
        "id": resource.id,
        "revision": resource.revision,
        "kind": resource.kind,
        "name": resource.name,
        "version": resource.current.version,
        "content": resource.current.content,
        "digest": resource.current.digest,
        "createdAt": time(resource.created_at),
        "updatedAt": time(resource.updated_at),
    });
    if !resource.description.is_empty() {
        shown["description"] = json!(resource.description);
    }
    if let Some(source) = resource.current.source {
        shown["source"] = json!(source);
    }
    typed(shown)
}

fn version_shown(version: ResourceVersion) -> Result<RuntimeResourceVersion, Refusal> {
    let mut shown = json!({
        "version": version.version,
        "content": version.content,
        "digest": version.digest,
        "createdAt": time(version.created_at),
    });
    for (key, value) in [("source", version.source), ("note", version.note)] {
        if let Some(value) = value {
            shown[key] = json!(value);
        }
    }
    typed(shown)
}

/// A path inside the repository or an https address; `None` when it is blank.
fn source(given: &str) -> Result<Option<&str>, Failure> {
    let given = given.trim();
    let path = Path::new(given);
    let inside = !given.contains(':')
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if !inside && !given.starts_with("https://") {
        let message = "a source is a path inside the repository or an https address";
        return Err(invalid(message, "pattern@/source"));
    }
    Ok(Some(given).filter(|given| !given.is_empty()))
}

pub async fn list(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeResourceList>, Failure> {
    let found = api.resources.list(page.after.as_deref(), page.look_up());
    let (found, next_cursor) = page.cut(found.await?, |resource| &resource.id);
    let items = found.into_iter().map(shown).collect::<Result<_, _>>()?;
    Ok(Json(RuntimeResourceList { items, next_cursor }))
}

pub async fn get(
    State(api): State<Arc<Api>>,
    Id(id): Id,
) -> Result<Json<RuntimeResource>, Failure> {
    Ok(Json(shown(api.resources.get(&id).await?)?))
}

pub async fn create(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCreateResource>,
) -> Result<Response, Failure> {
    let command = body.command("createResource")?;
    let given = body.value;
    let new = NewResource {
        kind: &given.kind.to_string(),
        name: named(&given.name)?,
        description: given.description.as_deref().unwrap_or_default().trim(),
        content: &given.content,
        source: given.source.as_deref().map(source).transpose()?.flatten(),
    };
    let answer = |resource| text(&shown(resource)?);
    let created = api.resources.create(command, new, &answer).await?;
    Ok(stored(StatusCode::CREATED, created))
}

pub async fn update(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeUpdateResource>,
) -> Result<Json<RuntimeResource>, Failure> {
    let given = body.value;
    let edit = ResourceEdit {
        name: given.name.as_deref().map(named).transpose()?,
        description: given.description.as_deref().map(str::trim),
        content: &given.content,
        source: given.source.as_deref().map(source).transpose()?,
        note: given
            .note
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty()),
    };
    let changed = api.resources.update(&id, given.expected_revision, edit);
    Ok(Json(shown(changed.await?)?))
}

pub async fn delete(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    Revision(expected): Revision,
) -> Result<StatusCode, Failure> {
    api.resources.delete(&id, expected).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn versions(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    page: Page,
) -> Result<Json<RuntimeResourceVersionList>, Failure> {
    let found = api
        .resources
        .versions(&id, number_in(&page)?, page.look_up());
    let found = found.await?.into_iter().map(|v| (v.version.to_string(), v));
    let (found, next_cursor) = page.cut(found.collect(), |(number, _)| number);
    let items = found.into_iter().map(|(_, version)| version_shown(version));
    Ok(Json(RuntimeResourceVersionList {
        items: items.collect::<Result<_, _>>()?,
        next_cursor,
    }))
}
