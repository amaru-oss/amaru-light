//! The check of what a project needs of GitHub and of its tracker.

use super::{
    Api, Body, Failure, Id,
    answer::{broken, stored, text},
    diagnostics::report,
    projects::bot_login,
    settings::{PROJECT, Resolved},
};
use crate::domain::{Issues, JiraProject, Needs, Project, Refusal};
use amaru_contracts::types::{RuntimeCommand, RuntimeDiagnostics};
use axum::{extract::State, http::StatusCode, response::Response};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

/// The last check of each project, until the next start. One of older settings
/// says nothing about the project as it is.
#[derive(Debug, Default)]
pub struct Checked(Mutex<HashMap<String, (i64, RuntimeDiagnostics)>>);

impl Checked {
    fn keep(&self, project: &Project, found: RuntimeDiagnostics) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(project.id.clone(), (project.revision, found));
    }

    pub(super) fn of(&self, project: &Project) -> Option<RuntimeDiagnostics> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (revision, found) = all.get(&project.id)?;
        (*revision == project.revision).then(|| found.clone())
    }

    pub(super) fn forget(&self, project: &str) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(project);
    }
}

pub async fn check(
    State(api): State<Arc<Api>>,
    Id(id): Id,
    body: Body<RuntimeCommand>,
) -> Result<Response, Failure> {
    let command = body.command("checkProjectAccess")?;
    // GitHub is not asked again for a request that was answered.
    if let Some(answer) = api.answers.find(command.clone()).await? {
        return Ok(stored(StatusCode::OK, answer));
    }
    let project = api.projects.get(&id).await?;
    let needs = needs(&project, &resolved(&api, &project)?, bot_login(&api).await?);
    let all = api.until_stopped(api.forge.reach(&needs)).await?;
    let found = report(&all)?;
    let answer = api.answers.keep(command, text(&found)?).await?;
    api.checked.keep(&project, found);
    Ok(stored(StatusCode::OK, answer))
}

/// The settings of the project with their defaults.
fn resolved(api: &Api, project: &Project) -> Result<Value, Refusal> {
    let given: Value = serde_json::from_str(&project.settings).map_err(broken)?;
    Ok(Resolved::new(&api.schemas, PROJECT, &given)?.values)
}

fn needs(project: &Project, settings: &Value, bot: Option<String>) -> Needs {
    let review = &settings["review"];
    Needs {
        repository: project.repository.clone(),
        fork: word(&settings["fork"]),
        issues: issues(&settings["tracker"]),
        labels_pulls: settings["pullRequestReview"]["enabled"] == true,
        asks_again: review["respond"] == true && review["requestReviewAgain"] == true,
        bot,
    }
}

fn word(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn issues(tracker: &Value) -> Issues {
    let must = |name: &str| word(&tracker[name]).unwrap_or_default();
    if tracker["kind"] == "jira" {
        return Issues::Jira(JiraProject {
            url: must("url"),
            key: must("projectKey"),
            secret: must("credentialRef"),
            user: word(&tracker["user"]),
            comments: tracker["comment"] == true,
        });
    }
    word(&tracker["repository"]).map_or(Issues::Here, Issues::Of)
}
