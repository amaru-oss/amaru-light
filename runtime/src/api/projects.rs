//! Projects and the policy. Both are stored as the operator gave them, so that
//! a default can still change under a value that nobody chose. A project is
//! answered like that too. The policy is answered with its defaults filled in,
//! so sending that answer back makes every default a chosen value.

use super::{
    Api, Body, Failure, Id, Page, Revision,
    auth::time,
    settings::{POLICY, Resolved, check_policy, check_project},
    stored,
};
use crate::domain::{Policy, ProfileUse, Project, ProjectText, Refusal};
use amaru_contracts::types::{
    RuntimeCreateProject, RuntimePolicy, RuntimeProject, RuntimeProjectList,
    RuntimeProjectSettings, RuntimeProjectSource, RuntimeUpdatePolicy, RuntimeUpdateProject,
};
use axum::{Json, extract::State, http::StatusCode, response::Response};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

fn broken(error: serde_json::Error) -> Refusal {
    Refusal::Failed(Box::new(error))
}

fn text(value: &impl Serialize) -> Result<String, Refusal> {
    serde_json::to_string(value).map_err(broken)
}

fn shown(api: &Api, project: Project) -> Result<RuntimeProject, Refusal> {
    Ok(RuntimeProject {
        access: api.checked.of(&project),
        settings: serde_json::from_str(&project.settings).map_err(broken)?,
        id: project.id,
        repository: project.repository,
        revision: project.revision,
        created_at: time(project.created_at),
        updated_at: time(project.updated_at),
        // No file declares a project, and nobody knows yet whether an account is
        // signed in.
        source: RuntimeProjectSource::Stored,
        sign_in_needed: Vec::new(),
    })
}

/// What the settings of a project say, and the profiles that they name.
struct Written {
    json: String,
    profiles: Vec<(ProfileUse, String)>,
    own_accounts: bool,
}

impl Written {
    fn new(settings: &RuntimeProjectSettings) -> Result<Self, Refusal> {
        let given = serde_json::to_value(settings).map_err(broken)?;
        let (effort, review) = (&given["effort"], &given["pullRequestReview"]);
        let mut named = vec![
            (ProfileUse::Default, &given["defaultProfileId"]),
            (ProfileUse::Reviewer, &given["review"]["reviewerProfileId"]),
            (ProfileUse::Triage, &effort["triageProfileId"]),
        ];
        let list = |of: &'_ Value| of.as_array().cloned().unwrap_or_default();
        let (levels, reviewers) = (
            list(&effort["profiles"]),
            list(&review["reviewerProfileIds"]),
        );
        let levels = levels.iter().map(|of| &of["profileId"]).enumerate();
        named.extend(levels.map(|(at, id)| (ProfileUse::Effort(at), id)));
        let reviewers = reviewers.iter().enumerate();
        named.extend(reviewers.map(|(at, id)| (ProfileUse::PullRequest(at), id)));
        let id = |(place, id): (_, &Value)| Some((place, id.as_str()?.to_owned()));
        Ok(Self {
            profiles: named.into_iter().filter_map(id).collect(),
            own_accounts: given["projectAccountsOnly"] == true,
            json: text(settings)?,
        })
    }

    fn text(&self) -> ProjectText<'_> {
        ProjectText {
            json: &self.json,
            profiles: &self.profiles,
            own_accounts: self.own_accounts,
        }
    }
}

pub async fn list(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeProjectList>, Failure> {
    let found = api.projects.list(page.after.as_deref(), page.look_up());
    let (projects, next_cursor) = page.cut(found.await?, |project| &project.id);
    let items: Result<Vec<_>, _> = projects.into_iter().map(|one| shown(&api, one)).collect();
    Ok(Json(RuntimeProjectList {
        items: items?,
        next_cursor,
    }))
}

pub async fn get(State(api): State<Arc<Api>>, Id(id): Id) -> Result<Json<RuntimeProject>, Failure> {
    Ok(Json(shown(&api, api.projects.get(&id).await?)?))
}

pub async fn create(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeCreateProject>,
) -> Result<Response, Failure> {
    let command = body.command("createProject")?;
    let new = body.value;
    check_project(&api, &new.repository, &new.settings)?;
    let written = Written::new(&new.settings)?;
    let answer = |project| text(&shown(&api, project)?);
    let created = api
        .projects
        .create(command, &new.repository, written.text(), &answer);
    Ok(stored(StatusCode::CREATED, created.await?))
}

pub async fn update(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeUpdateProject>,
) -> Result<Json<RuntimeProject>, Failure> {
    let RuntimeUpdateProject {
        expected_revision,
        settings,
    } = body.value;
    // A project keeps its repository.
    let repository = api.projects.get(&id).await?.repository;
    check_project(&api, &repository, &settings)?;
    let written = Written::new(&settings)?;
    let project = api.projects.update(&id, expected_revision, written.text());
    Ok(Json(shown(&api, project.await?)?))
}

pub async fn delete(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    Revision(expected): Revision,
) -> Result<StatusCode, Failure> {
    api.projects.delete(&id, expected).await?;
    api.checked.forget(&id);
    Ok(StatusCode::NO_CONTENT)
}

fn effective(api: &Api, policy: &Policy) -> Result<Json<RuntimePolicy>, Refusal> {
    let given: serde_json::Value = serde_json::from_str(&policy.values).map_err(broken)?;
    let given = json!({ "expectedRevision": policy.revision, "policy": given });
    let mut all = Resolved::new(&api.schemas, POLICY, &given)?.values;
    Ok(Json(RuntimePolicy {
        revision: policy.revision,
        effective: serde_json::from_value(all["policy"].take()).map_err(broken)?,
        // No file declares the policy.
        read_only_keys: Vec::new(),
    }))
}

/// How many tickets may run at the same time.
pub async fn max_parallel(api: &Api) -> Result<serde_json::Value, Refusal> {
    let Json(policy) = effective(api, &api.projects.policy().await?)?;
    let all = serde_json::to_value(&policy.effective).map_err(broken)?;
    Ok(all["maxParallel"].clone())
}

/// The login that is meant to do the work, when the policy names one.
pub async fn bot_login(api: &Api) -> Result<Option<String>, Refusal> {
    let policy = api.projects.policy().await?;
    let given: Value = serde_json::from_str(&policy.values).map_err(broken)?;
    Ok(given["botLogin"].as_str().map(str::to_owned))
}

pub async fn get_policy(State(api): State<Arc<Api>>) -> Result<Json<RuntimePolicy>, Failure> {
    Ok(effective(&api, &api.projects.policy().await?)?)
}

pub async fn update_policy(
    State(api): State<Arc<Api>>,
    body: Body<RuntimeUpdatePolicy>,
) -> Result<Json<RuntimePolicy>, Failure> {
    let RuntimeUpdatePolicy {
        expected_revision,
        policy,
    } = body.value;
    check_policy(&serde_json::to_value(&policy).map_err(broken)?)?;
    let values = text(&policy)?;
    let set = api.projects.set_policy(expected_revision, &values).await?;
    api.checked.forget_all();
    Ok(effective(&api, &set)?)
}
