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
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// The last check of each project, until the next start or a change of what it
/// was made with: the settings, a secret or the policy.
#[derive(Debug, Default)]
pub struct Checked(Mutex<Kept>);

#[derive(Debug, Default)]
struct Kept {
    /// The number of the check that started last.
    last: u64,
    /// Checks up to this number started before a secret or the policy changed.
    outdated: u64,
    by_project: HashMap<String, Entry>,
}

#[derive(Debug)]
struct Entry {
    /// Checks up to this number are not newer.
    number: u64,
    /// The revision of the settings, and what was found. `None` when the project
    /// was deleted.
    found: Option<(i64, RuntimeDiagnostics)>,
}

impl Checked {
    fn all(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Number a check, before it reads what it depends on.
    fn start(&self) -> u64 {
        let mut all = self.all();
        all.last += 1;
        all.last
    }

    /// Keep what the check `number` found, unless a newer check or a change came
    /// since it started.
    fn keep(&self, number: u64, project: &Project, found: RuntimeDiagnostics) {
        let mut all = self.all();
        let known = all.by_project.get(&project.id).map_or(0, |one| one.number);
        if number > known.max(all.outdated) {
            let found = Some((project.revision, found));
            let entry = Entry { number, found };
            all.by_project.insert(project.id.clone(), entry);
        }
    }

    pub(super) fn of(&self, project: &Project) -> Option<RuntimeDiagnostics> {
        let all = self.all();
        let (revision, found) = all.by_project.get(&project.id)?.found.as_ref()?;
        (*revision == project.revision).then(|| found.clone())
    }

    /// The project is gone. A check that still runs is not kept.
    pub(super) fn forget(&self, project: &str) {
        let mut all = self.all();
        let entry = Entry {
            number: all.last,
            found: None,
        };
        all.by_project.insert(project.to_owned(), entry);
    }

    /// A secret or the policy changed, which any check can depend on.
    pub(super) fn forget_all(&self) {
        let mut all = self.all();
        all.outdated = all.last;
        all.by_project.clear();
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
    let number = api.checked.start();
    let project = api.projects.get(&id).await?;
    let needs = needs(&project, &resolved(&api, &project)?, bot_login(&api).await?);
    let all = api.until_stopped(api.forge.reach(&needs)).await?;
    let found = report(&all)?;
    let answer = api.answers.keep(command, text(&found)?).await?;
    api.checked.keep(number, &project, found);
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use serde_json::json;

    fn project() -> Project {
        Project {
            id: "one".into(),
            repository: "acme/app".into(),
            revision: 1,
            settings: "{}".into(),
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    fn found(ready: bool) -> RuntimeDiagnostics {
        let it = json!({ "ready": ready, "checkedAt": "2026-12-29T00:00:00Z", "checks": [] });
        serde_json::from_value(it).unwrap()
    }

    #[test]
    fn a_slow_check_does_not_replace_a_newer_one() {
        let checked = Checked::default();
        let (slow, new) = (checked.start(), checked.start());
        checked.keep(new, &project(), found(true));
        checked.keep(slow, &project(), found(false));
        assert!(checked.of(&project()).unwrap().ready);
    }

    #[test]
    fn a_check_does_not_bring_back_a_deleted_project() {
        let checked = Checked::default();
        let number = checked.start();
        checked.forget("one");
        checked.keep(number, &project(), found(true));
        assert!(checked.of(&project()).is_none());
    }
}
