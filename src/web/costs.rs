//! Cost analytics API: session costs by ticket, project and overall.

use super::{
    Web,
    api::{ApiError, ApiResult},
};
use crate::db::{CostBreakdown, CostSummary, SessionCost};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize};

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/costs", get(costs_overview))
        .route("/api/costs/tickets/{id}", get(ticket_costs))
        .route("/api/costs/projects/{owner}/{name}", get(project_costs))
}

#[derive(Debug, Deserialize)]
struct CostQuery {
    /// `day`, `week` or `month`; without it every record counts.
    period: Option<String>,
}

fn since(period: Option<&str>) -> Result<Option<String>, ApiError> {
    let now = chrono::Utc::now();
    match period {
        None | Some("all") => Ok(None),
        Some("day") => Ok(Some((now - chrono::Duration::days(1)).to_rfc3339())),
        Some("week") => Ok(Some((now - chrono::Duration::days(7)).to_rfc3339())),
        Some("month") => Ok(Some((now - chrono::Duration::days(30)).to_rfc3339())),
        Some(other) => Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("period must be day, week, month or all, not {other}"),
        )),
    }
}

#[derive(Debug, Serialize)]
struct CostsOverview {
    summary: CostSummary,
    by_project: Vec<CostBreakdown>,
}

fn sum_breakdowns(items: &[CostBreakdown]) -> CostSummary {
    items.iter().fold(CostSummary::default(), |mut acc, b| {
        acc.total_cost_usd += b.summary.total_cost_usd;
        acc.total_input_tokens += b.summary.total_input_tokens;
        acc.total_output_tokens += b.summary.total_output_tokens;
        acc.total_cache_tokens += b.summary.total_cache_tokens;
        acc.total_turns += b.summary.total_turns;
        acc.total_duration_secs += b.summary.total_duration_secs;
        acc.session_count += b.summary.session_count;
        acc
    })
}

async fn costs_overview(
    State(web): State<Web>,
    Query(q): Query<CostQuery>,
) -> ApiResult<CostsOverview> {
    let cutoff = since(q.period.as_deref())?;
    let by_project = web.svc.store.costs_by_project(cutoff.as_deref())?;
    Ok(Json(CostsOverview {
        summary: sum_breakdowns(&by_project),
        by_project,
    }))
}

#[derive(Debug, Serialize)]
struct TicketCosts {
    summary: CostSummary,
    sessions: Vec<SessionCost>,
}

async fn ticket_costs(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<TicketCosts> {
    let _ticket = web
        .svc
        .store
        .get(id)?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no ticket {id}")))?;
    let summary = web.svc.store.ticket_cost_summary(id)?;
    let sessions = web.svc.store.ticket_costs(id)?;
    Ok(Json(TicketCosts { summary, sessions }))
}

#[derive(Debug, Serialize)]
struct ProjectCosts {
    repo: String,
    summary: CostSummary,
    by_model: Vec<CostBreakdown>,
    by_runtime: Vec<CostBreakdown>,
}

async fn project_costs(
    State(web): State<Web>,
    Path((owner, name)): Path<(String, String)>,
    Query(q): Query<CostQuery>,
) -> ApiResult<ProjectCosts> {
    let repo = format!("{owner}/{name}");
    let _ = web.svc.settings.project(&repo).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            format!("{repo} is not a configured project"),
        )
    })?;
    let cutoff = since(q.period.as_deref())?;
    let store = &web.svc.store;
    let by_model = store.project_costs_by_model(&repo, cutoff.as_deref())?;
    let by_runtime = store.project_costs_by_runtime(&repo, cutoff.as_deref())?;
    Ok(Json(ProjectCosts {
        summary: sum_breakdowns(&by_model),
        repo,
        by_model,
        by_runtime,
    }))
}
