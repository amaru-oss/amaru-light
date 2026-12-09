//! The JSON API under `/api`.

use super::{
    Web,
    browse::{self, ListQuery},
};
use crate::{
    actions::{self, Claimed, Triggered},
    agents::InUse,
    db::{CheckSkip, Event, Guidance, Listed},
    lifecycle::Services,
    settings::{AgentSettings, DaemonSettings, ProjectSettings, span_text},
    ticket::State as TicketState,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Tickets returned at most by one list request.
const MAX_TICKETS: i64 = 500;
/// Events returned at most by one request; ask again with `after`.
const MAX_EVENTS: usize = 1_000;

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/info", get(info))
        .route("/api/tickets", get(tickets).post(claim))
        .route("/api/tickets/{id}", get(ticket))
        .route("/api/tickets/{id}/events", get(events))
        .route("/api/tickets/{id}/pending", get(pending))
        .route("/api/tickets/{id}/unblock", post(unblock))
        .route("/api/tickets/{id}/guide", post(guide))
        .route("/api/tickets/{id}/skip-checks", post(skip_checks))
        .route("/api/tickets/{id}/publish", post(publish))
        .route("/api/tickets/{id}/cancel", post(cancel))
        .route("/api/tickets/{id}/agent", post(choose_agent))
        .route("/api/projects/agent", post(default_agent))
        .merge(trigger_routes())
}

fn trigger_routes() -> Router<Web> {
    Router::new()
        .route("/api/issues/{owner}/{name}/{number}/implement", post(implement_issue))
        .route("/api/prs/{owner}/{name}/{number}/adopt", post(adopt_pr).delete(stop_adopt_pr))
        .route("/api/prs/{owner}/{name}/{number}/review", post(review_pr))
        .route("/api/prs/{owner}/{name}/{number}/fix-ci", post(fix_ci_pr))
        .route("/api/prs/{owner}/{name}/{number}/backport", post(backport_pr))
}

/// An error with the HTTP status it maps to.
#[derive(Debug)]
pub(super) struct ApiError(StatusCode, String);

impl ApiError {
    pub(super) const fn new(status: StatusCode, message: String) -> Self {
        Self(status, message)
    }

    /// Invalid input, or a conflict when something still uses the item.
    pub(super) fn rejected(error: &anyhow::Error) -> Self {
        let status = if error.downcast_ref::<InUse>().is_some() {
            StatusCode::CONFLICT
        } else {
            StatusCode::UNPROCESSABLE_ENTITY
        };
        Self(status, format!("{error:#}"))
    }

    pub(super) fn message(&self) -> &str {
        &self.1
    }

    fn not_found(id: i64) -> Self {
        Self(StatusCode::NOT_FOUND, format!("no ticket {id}"))
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        if error.downcast_ref::<InUse>().is_some() {
            return Self::rejected(&error);
        }
        Self(StatusCode::INTERNAL_SERVER_ERROR, format!("{error:#}"))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

pub(super) type ApiResult<T> = Result<Json<T>, ApiError>;

/// A ticket with links for the page.
#[derive(Debug, Serialize)]
pub(super) struct TicketView {
    #[serde(flatten)]
    listed: Listed,
    /// `owner/name#42` or the Jira key.
    reference: String,
    issue_url: String,
    pr_url: Option<String>,
    branch_url: Option<String>,
    /// The agent that works on the ticket now.
    agent: Option<String>,
}

pub(super) fn view(svc: &Services, listed: Listed) -> TicketView {
    let t = &listed.ticket;
    let issue_url = svc.settings.project(&t.repo).map_or_else(
        || format!("https://github.com/{}/issues/{}", t.repo, t.number),
        |p| p.issue_url(t.number),
    );
    let pr_url = t
        .pr_number
        .map(|n| format!("https://github.com/{}/pull/{n}", t.repo));
    let push_repo = svc
        .settings
        .project(&t.repo)
        .and_then(|p| p.fork.clone())
        .unwrap_or_else(|| t.repo.clone());
    let branch_url = t
        .branch
        .as_ref()
        .map(|b| format!("https://github.com/{push_repo}/tree/{b}"));
    let agent = svc
        .settings
        .project(&t.repo)
        .and_then(|p| svc.ticket_agent(p, t).ok());
    TicketView {
        reference: listed.ticket.reference(),
        agent,
        listed,
        issue_url,
        pr_url,
        branch_url,
    }
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

/// A project, with the agents it waits for: no work is claimed or started
/// for it while one of them is not signed in.
fn project(svc: &Services, p: &ProjectSettings) -> Value {
    let agent = svc.default_agent(p).unwrap_or_else(|_| p.agent.clone());
    let agents = svc.project_agents(p).unwrap_or_default();
    let waiting: Vec<&String> = agents.iter().filter(|a| !svc.sign_ins.ready(a)).collect();
    json!({
        "repo": p.repo,
        "fork": p.fork,
        "jira": p.jira.as_ref().map(|j| format!("{} ({})", j.project, j.url)),
        "tickets_from": p.tickets_from,
        "base_branch": p.base_branch,
        "agent_detail": super::profiles::detail(svc, &agent),
        "agent": agent,
        "configured_agent": p.agent,
        "labels": p.intake.labels,
        "analyze_label": p.intake.analyze_label,
        "assignee": p.intake.assignee,
        "checks": p.checks.iter().map(|c| &c.name).collect::<Vec<_>>(),
        "self_review": p.review.self_review,
        "reviewers": p.review.reviewers,
        "waiting_for_sign_in": waiting,
        "jira_token_set": p.jira.as_ref().is_some_and(|j| j.token().is_some()),
        "source": if svc.settings.sources.file_project(&p.repo) { "file" } else { "web" },
        "settings": p,
    })
}

/// An agent's settings, with the names of its environment variables but
/// never their values: they may hold keys.
fn agent_settings(a: &AgentSettings) -> Value {
    json!({
        "driver": a.driver,
        "command": a.command,
        "args": a.args,
        "env_names": a.env.keys().collect::<Vec<_>>(),
        "setup": a.setup,
        "instructions": a.instructions,
        "install": a.install,
    })
}

/// The daemon file, as far as the page shows it.
fn daemon(d: &DaemonSettings) -> Value {
    let agents: serde_json::Map<String, Value> = d
        .agents
        .iter()
        .map(|(name, a)| (name.clone(), agent_settings(a)))
        .collect();
    json!({
        "state_dir": d.state_dir,
        "poll_interval": span_text(d.poll_interval.0),
        "max_parallel": d.max_parallel,
        "gh": d.gh,
        "bot_login": d.bot_login,
        "web": d.web,
        "guard": d.guard,
        "agents": agents,
    })
}

/// The ticket states, and which hold a slot or end a ticket.
fn states() -> Vec<Value> {
    TicketState::ALL
        .iter()
        .map(|s| json!({ "name": s, "active": s.needs_slot(), "terminal": s.is_terminal() }))
        .collect()
}

async fn info(State(web): State<Web>) -> Json<Value> {
    let settings = &web.svc.settings;
    let projects: Vec<Value> = settings
        .projects
        .iter()
        .map(|p| project(&web.svc, p))
        .collect();
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "poll_interval_seconds": settings.daemon.poll_interval.0.as_secs(),
        "max_parallel": settings.daemon.max_parallel,
        "bot_login": settings.daemon.bot_login,
        "projects": projects,
        "agents": web.svc.sign_ins.all(),
        "agent_names": settings.daemon.agents.keys().collect::<Vec<_>>(),
        "agent_options": super::profiles::options(&web.svc),
        "states": states(),
        "daemon": daemon(&settings.daemon),
        "sources": settings.sources,
        "setup_needed": super::setup::needed(&web),
    }))
}

/// The newest tickets; with `page`, one page of the tickets the query finds.
async fn tickets(State(web): State<Web>, Query(q): Query<ListQuery>) -> Result<Response, ApiError> {
    if let Some(page) = q.page {
        return Ok(Json(browse::page(&web, &q, page)?).into_response());
    }
    let limit = q.limit.unwrap_or(200).clamp(1, MAX_TICKETS);
    let all = web.svc.store.listed(limit)?;
    let views: Vec<TicketView> = all.into_iter().map(|l| view(&web.svc, l)).collect();
    Ok(Json(views).into_response())
}

fn load(web: &Web, id: i64) -> Result<TicketView, ApiError> {
    let listed = web.svc.store.get_listed(id)?;
    Ok(view(
        &web.svc,
        listed.ok_or_else(|| ApiError::not_found(id))?,
    ))
}

async fn ticket(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<TicketView> {
    Ok(Json(load(&web, id)?))
}

#[derive(Debug, Deserialize)]
struct EventQuery {
    after: Option<i64>,
    /// Only the events of this workflow run.
    run: Option<i64>,
}

async fn events(
    State(web): State<Web>,
    Path(id): Path<i64>,
    Query(q): Query<EventQuery>,
) -> ApiResult<Vec<Event>> {
    load(&web, id)?;
    let mut all = web
        .svc
        .store
        .events_where(id, q.after.unwrap_or(0), q.run)?;
    all.truncate(MAX_EVENTS);
    Ok(Json(all))
}

/// What the operator asked for that the ticket's agent has not had yet.
#[derive(Debug, Serialize)]
struct Pending {
    guidance: Vec<Guidance>,
    check_skips: Vec<CheckSkip>,
}

async fn pending(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<Pending> {
    load(&web, id)?;
    Ok(Json(Pending {
        guidance: web.svc.store.pending_guidance(id)?,
        check_skips: web.svc.store.pending_check_skips(id)?,
    }))
}

#[derive(Debug, Deserialize)]
struct ClaimBody {
    issue: String,
    /// Analyze the issue and comment on it instead of implementing it.
    #[serde(default)]
    analyze: bool,
    /// The agent to work on it instead of the project's default.
    #[serde(default)]
    agent: Option<String>,
}

async fn claim(State(web): State<Web>, Json(body): Json<ClaimBody>) -> Response {
    let (status, outcome, ticket) = match actions::claim(
        &web.svc,
        &body.issue,
        body.analyze,
        body.agent.as_deref().filter(|a| !a.is_empty()),
    )
    .await
    {
        Ok(Claimed::Queued(t)) => (StatusCode::CREATED, "queued", t),
        Ok(Claimed::Exists(t)) => (StatusCode::OK, "exists", t),
        Err(e) => return ApiError::rejected(&e).into_response(),
    };
    match load(&web, ticket.id) {
        Ok(view) => (status, Json(json!({ "outcome": outcome, "ticket": view }))).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn unblock(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<TicketView> {
    load(&web, id)?;
    actions::resume(&web.svc, id)
        .await
        .map_err(|e| ApiError::rejected(&e))?;
    Ok(Json(load(&web, id)?))
}

async fn skip_checks(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<TicketView> {
    load(&web, id)?;
    actions::skip_checks(&web.svc, id, "web")
        .await
        .map_err(|e| ApiError::rejected(&e))?;
    Ok(Json(load(&web, id)?))
}

async fn publish(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<TicketView> {
    load(&web, id)?;
    actions::publish(&web.svc, id, "web")
        .await
        .map_err(|e| ApiError::rejected(&e))?;
    Ok(Json(load(&web, id)?))
}

async fn cancel(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<TicketView> {
    load(&web, id)?;
    actions::cancel(&web.svc, id).map_err(|e| ApiError::rejected(&e))?;
    Ok(Json(load(&web, id)?))
}

#[derive(Debug, Deserialize)]
struct GuideBody {
    text: String,
}

async fn guide(
    State(web): State<Web>,
    Path(id): Path<i64>,
    Json(body): Json<GuideBody>,
) -> ApiResult<TicketView> {
    load(&web, id)?;
    actions::guide(&web.svc, id, &body.text, "web")
        .await
        .map_err(|e| ApiError::rejected(&e))?;
    Ok(Json(load(&web, id)?))
}

#[derive(Debug, Deserialize)]
struct AgentBody {
    agent: String,
}

async fn choose_agent(
    State(web): State<Web>,
    Path(id): Path<i64>,
    Json(body): Json<AgentBody>,
) -> ApiResult<TicketView> {
    load(&web, id)?;
    actions::choose_agent(&web.svc, id, &body.agent, "web").map_err(|e| ApiError::rejected(&e))?;
    Ok(Json(load(&web, id)?))
}

#[derive(Debug, Deserialize)]
struct DefaultAgentBody {
    repo: String,
    /// Empty or missing: back to the agent in the project file.
    #[serde(default)]
    agent: Option<String>,
}

async fn default_agent(
    State(web): State<Web>,
    Json(body): Json<DefaultAgentBody>,
) -> ApiResult<Value> {
    let agent = body.agent.as_deref().filter(|a| !a.is_empty());
    let now = actions::choose_default_agent(&web.svc, &body.repo, agent)
        .map_err(|e| ApiError::rejected(&e))?;
    let project = web
        .svc
        .settings
        .project(&body.repo)
        .map(|p| project(&web.svc, p));
    Ok(Json(json!({ "agent": now, "project": project })))
}

// ── Manual action triggers ──────────────────────────────────────────

type RepoPath = (String, String, u64);

fn repo_name((owner, name, _): &RepoPath) -> String {
    format!("{owner}/{name}")
}

#[derive(Debug, Default, Deserialize)]
struct ImplementBody {
    #[serde(default)]
    analyze: bool,
    #[serde(default)]
    agent: Option<String>,
}

async fn implement_issue(
    State(web): State<Web>,
    Path(path): Path<RepoPath>,
    body: Result<Json<ImplementBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let repo = repo_name(&path);
    let number = path.2;
    let body = body.unwrap_or_else(|_| Json(ImplementBody::default()));
    let analyze = body.analyze;
    let agent = body.agent.as_deref().filter(|a| !a.is_empty());
    let reference = format!("{repo}#{number}");
    let (status, outcome, ticket) =
        match actions::claim(&web.svc, &reference, analyze, agent).await {
            Ok(Claimed::Queued(t)) => (StatusCode::CREATED, "queued", t),
            Ok(Claimed::Exists(t)) => (StatusCode::OK, "exists", t),
            Err(e) => return ApiError::rejected(&e).into_response(),
        };
    match load(&web, ticket.id) {
        Ok(v) => (status, Json(json!({ "outcome": outcome, "ticket": v }))).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn adopt_pr(State(web): State<Web>, Path(path): Path<RepoPath>) -> Response {
    pr_action(&web, &path, "adopt", None).await
}

async fn stop_adopt_pr(State(web): State<Web>, Path(path): Path<RepoPath>) -> Response {
    let repo = repo_name(&path);
    match actions::cancel_pr_ticket(&web.svc, &repo, path.2) {
        Ok(ticket) => match load(&web, ticket.id) {
            Ok(v) => Json(v).into_response(),
            Err(e) => e.into_response(),
        },
        Err(e) => ApiError::rejected(&e).into_response(),
    }
}

async fn review_pr(State(web): State<Web>, Path(path): Path<RepoPath>) -> Response {
    pr_action(&web, &path, "review", None).await
}

async fn fix_ci_pr(State(web): State<Web>, Path(path): Path<RepoPath>) -> Response {
    pr_action(&web, &path, "fix-ci", None).await
}

#[derive(Debug, Deserialize)]
struct BackportBody {
    target_branches: Vec<String>,
}

async fn backport_pr(
    State(web): State<Web>,
    Path(path): Path<RepoPath>,
    Json(body): Json<BackportBody>,
) -> Response {
    if body.target_branches.is_empty() {
        return ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "target_branches must not be empty".into(),
        )
        .into_response();
    }
    let extra = json!({ "target_branches": body.target_branches });
    pr_action(&web, &path, "backport", Some(&extra)).await
}

async fn pr_action(web: &Web, path: &RepoPath, workflow: &str, extra: Option<&Value>) -> Response {
    let repo = repo_name(path);
    match actions::trigger_pr_action(&web.svc, &repo, path.2, workflow, extra).await {
        Ok(Triggered::Created(t)) => match load(web, t.id) {
            Ok(v) => {
                (StatusCode::CREATED, Json(json!({ "outcome": "created", "ticket": v })))
                    .into_response()
            }
            Err(e) => e.into_response(),
        },
        Ok(Triggered::Exists(t)) => match load(web, t.id) {
            Ok(v) => {
                (StatusCode::OK, Json(json!({ "outcome": "exists", "ticket": v }))).into_response()
            }
            Err(e) => e.into_response(),
        },
        Err(e) => ApiError::rejected(&e).into_response(),
    }
}
