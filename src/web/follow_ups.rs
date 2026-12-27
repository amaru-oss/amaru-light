//! The possible follow-ups of a ticket, and what a person does with each.

use super::{
    Web,
    api::{ApiError, ApiResult, load},
};
use crate::{
    actions,
    db::{FollowUp, FollowUpStatus},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/tickets/{id}/follow-ups", get(list))
        .route("/api/tickets/{id}/follow-ups/{note}/fix", post(fix))
        .route("/api/tickets/{id}/follow-ups/{note}/dismiss", post(dismiss))
        .route("/api/tickets/{id}/follow-ups/{note}/issue", post(issue))
}

#[derive(Debug, Serialize)]
struct FollowUps {
    follow_ups: Vec<FollowUpView>,
    /// Where an issue for one is opened: `owner/name`, or `Jira`. None when the
    /// project is gone.
    issues_in: Option<String>,
    /// The pull request is open, so a note can be fixed in it.
    can_fix: bool,
}

#[derive(Debug, Serialize)]
struct FollowUpView {
    #[serde(flatten)]
    follow_up: FollowUp,
    /// The title an issue for it starts with.
    title: String,
    /// The review round about it is over. That does not say that the agent changed
    /// something or answered: it may have skipped the note, or the prompt guard
    /// withheld it.
    round_over: bool,
}

fn all(web: &Web, id: i64) -> ApiResult<FollowUps> {
    let svc = &web.svc;
    let ticket = svc.store.get(id)?.ok_or_else(|| ApiError::not_found(id))?;
    let view = |follow_up: FollowUp| FollowUpView {
        title: actions::issue_title(&follow_up.feedback),
        round_over: follow_up.status == FollowUpStatus::Fix
            && ticket.handled_feedback.contains(&follow_up.feedback.id),
        follow_up: FollowUp {
            status: actions::follow_up_status(&ticket, &follow_up),
            ..follow_up
        },
    };
    Ok(Json(FollowUps {
        follow_ups: svc.store.follow_ups(id)?.into_iter().map(view).collect(),
        issues_in: svc.settings.project(&ticket.repo).map(actions::issues_in),
        can_fix: ticket.review_decision().is_some(),
    }))
}

async fn list(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<FollowUps> {
    all(&web, id)
}

async fn fix(State(web): State<Web>, Path((id, note)): Path<(i64, i64)>) -> ApiResult<FollowUps> {
    load(&web, id)?;
    actions::fix_follow_up(&web.svc, id, note, "web").map_err(|e| ApiError::rejected(&e))?;
    all(&web, id)
}

async fn dismiss(
    State(web): State<Web>,
    Path((id, note)): Path<(i64, i64)>,
) -> ApiResult<FollowUps> {
    load(&web, id)?;
    actions::dismiss_follow_up(&web.svc, id, note, "web").map_err(|e| ApiError::rejected(&e))?;
    all(&web, id)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueBody {
    title: String,
}

/// Open the issue in a task of its own: a page that is closed meanwhile must not
/// stop it between the tracker's answer and the store.
async fn issue(
    State(web): State<Web>,
    Path((id, note)): Path<(i64, i64)>,
    Json(body): Json<IssueBody>,
) -> ApiResult<FollowUps> {
    load(&web, id)?;
    let svc = Arc::clone(&web.svc);
    let opened = tokio::spawn(async move {
        actions::open_follow_up_issue(&svc, id, note, (&body.title, "web")).await
    });
    opened
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|e| ApiError::rejected(&e))?;
    all(&web, id)
}
