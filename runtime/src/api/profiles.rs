//! Profiles. What the operator wrote is stored as the JSON of the contract.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    answer::{broken, text, typed},
    auth::time,
    request::{invalid, named},
    stored,
};
use crate::domain::{Choice, Profile, ProfileText, Refusal};
use amaru_contracts::types::{
    RuntimeCreateProfile, RuntimeProfile, RuntimeProfileList, RuntimeUpdateProfile,
};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

fn shown(profile: &Profile) -> Result<RuntimeProfile, Refusal> {
    let mut shown: Map<String, Value> = serde_json::from_str(&profile.text).map_err(broken)?;
    shown.extend([
        ("id".to_owned(), json!(profile.id)),
        ("revision".to_owned(), json!(profile.revision)),
        ("createdAt".to_owned(), json!(time(profile.created_at))),
        ("updatedAt".to_owned(), json!(time(profile.updated_at))),
    ]);
    typed(shown.into())
}

/// Whether an agent CLI takes this as a model in its arguments: nothing that
/// looks like another one of them.
pub(super) fn is_model(model: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "._:/-[]@+".contains(c);
    !model.is_empty() && !model.starts_with('-') && model.chars().all(is_fine)
}

fn model(given: &str) -> Result<&str, Failure> {
    let model = given.trim();
    if !is_model(model) {
        let why = "a model is a name that the agent CLI takes, such as sonnet";
        return Err(invalid(why, "pattern@/model"));
    }
    Ok(model)
}

fn choices(profile: &Map<String, Value>) -> Result<Vec<Choice>, Failure> {
    let given = profile.get("resources").and_then(Value::as_array);
    let id = |of: &Value, key: &str| of[key].as_str().map(ToOwned::to_owned);
    let mut choices = Vec::new();
    for one in given.into_iter().flatten() {
        let choice = Choice {
            resource: id(one, "id").unwrap_or_default(),
            project: id(one, "projectId"),
        };
        if choices.contains(&choice) {
            let why = "a profile chooses a resource once for each project";
            return Err(invalid(why, "uniqueItems@/resources"));
        }
        choices.push(choice);
    }
    Ok(choices)
}

/// What a request says about a profile.
struct Written {
    json: String,
    role: String,
    driver: String,
    account: Option<String>,
    resources: Vec<Choice>,
}

impl Written {
    fn new(given: &impl Serialize) -> Result<Self, Failure> {
        let given = serde_json::to_value(given).map_err(broken)?;
        let mut profile: Map<String, Value> = typed(given)?;
        profile.remove("idempotencyKey");
        profile.remove("expectedRevision");
        let word = |key: &str| profile.get(key).and_then(Value::as_str);
        let name = named(word("name").unwrap_or_default())?.to_owned();
        let model = word("model").map(model).transpose()?.map(ToOwned::to_owned);
        let servers = profile.get("mcpServers");
        if servers.is_some_and(|servers| *servers != json!([])) {
            // The operations for MCP servers are not built yet.
            let why = "there is no such MCP server";
            return Err(invalid(why, "condition@/mcpServers/0/id"));
        }
        let (role, driver) = (word("roleId"), word("driverId"));
        let role = role.unwrap_or_default().to_owned();
        let driver = driver.unwrap_or_default().to_owned();
        let account = word("accountId").map(ToOwned::to_owned);
        let resources = choices(&profile)?;
        profile.insert("name".to_owned(), name.into());
        profile.extend(model.map(|model| ("model".to_owned(), model.into())));
        Ok(Self {
            json: text(&profile)?,
            role,
            driver,
            account,
            resources,
        })
    }

    fn text(&self) -> ProfileText<'_> {
        ProfileText {
            json: &self.json,
            role: &self.role,
            driver: &self.driver,
            account: self.account.as_deref(),
            resources: &self.resources,
        }
    }
}

pub async fn list(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeProfileList>, Failure> {
    let found = api.profiles.list(page.after.as_deref(), page.look_up());
    let (found, next_cursor) = page.cut(found.await?, |profile| &profile.id);
    let items = found.iter().map(shown).collect::<Result<_, _>>()?;
    Ok(Json(RuntimeProfileList { items, next_cursor }))
}

pub async fn get(State(api): State<Arc<Api>>, Id(id): Id) -> Result<Json<RuntimeProfile>, Failure> {
    Ok(Json(shown(&api.profiles.get(&id).await?)?))
}

pub async fn create(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCreateProfile>,
) -> Result<Response, Failure> {
    let command = body.command("createProfile")?;
    let written = Written::new(&body.value)?;
    let answer = |profile| text(&shown(&profile)?);
    let created = api.profiles.create(command, written.text(), &answer);
    Ok(stored(StatusCode::CREATED, created.await?))
}

pub async fn update(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeUpdateProfile>,
) -> Result<Json<RuntimeProfile>, Failure> {
    let written = Written::new(&body.value)?;
    let expected = body.value.expected_revision;
    let changed = api.profiles.update(&id, expected, written.text());
    Ok(Json(shown(&changed.await?)?))
}

pub async fn delete(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    Revision(expected): Revision,
) -> Result<StatusCode, Failure> {
    api.profiles.delete(&id, expected).await?;
    Ok(StatusCode::NO_CONTENT)
}
