//! Insights API: what the bot finished in a period, how often it needed a
//! person, and what it cost.

use super::{
    Web,
    api::{ApiError, ApiResult, issue_url, pr_url},
    costs::project,
};
use crate::{
    db::{AgentCost, Span, Store},
    insights::{Period, Work},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// The longest period, which bounds the tickets one request reads.
const MAX_DAYS: i64 = 366;
/// How many of the costliest tickets are listed.
const COSTLY: usize = 5;

pub(super) fn routes() -> Router<Web> {
    Router::new().route("/api/insights", get(insights))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InsightsQuery {
    from: String,
    to: String,
    /// `owner/name`; without it every project counts.
    project: Option<String>,
}

const fn refused(message: String) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn instant(name: &str, text: &str) -> Result<DateTime<Utc>, ApiError> {
    DateTime::parse_from_rfc3339(text)
        .map(|at| at.with_timezone(&Utc))
        .map_err(|_| {
            refused(format!(
                "{name} must be a time such as 2026-12-21T00:00:00Z, not {text}"
            ))
        })
}

fn period(q: &InsightsQuery) -> Result<Period, ApiError> {
    let (from, to) = (instant("from", &q.from)?, instant("to", &q.to)?);
    if from >= to {
        return Err(refused("from must be before to".into()));
    }
    if to - from > Duration::days(MAX_DAYS) {
        return Err(refused(format!("a period has at most {MAX_DAYS} days")));
    }
    Ok(Period { from, to })
}

#[derive(Debug, Default, Serialize)]
struct Cost {
    usd: f64,
    sessions: usize,
    /// Sessions whose CLI does not say what they cost.
    unpriced: usize,
    /// What the tickets cancelled in the period cost, in all their time.
    cancelled_usd: f64,
}

#[derive(Debug, Serialize)]
struct Agent {
    /// The profile's name; `null` for a bare runtime or a deleted profile.
    profile: Option<String>,
    runtime: String,
    model: Option<String>,
    usd: f64,
    sessions: usize,
    unpriced: usize,
}

impl From<AgentCost> for Agent {
    fn from(a: AgentCost) -> Self {
        Self {
            profile: a.profile,
            runtime: a.runtime,
            model: a.model,
            usd: a.usd,
            sessions: a.sessions,
            unpriced: a.unpriced,
        }
    }
}

#[derive(Debug, Serialize)]
struct Costly {
    ticket_id: i64,
    reference: String,
    title: String,
    url: String,
    usd: f64,
}

#[derive(Debug, Serialize)]
struct Insights {
    #[serde(flatten)]
    work: Work,
    cost: Cost,
    agents: Vec<Agent>,
    costly: Vec<Costly>,
}

async fn insights(State(web): State<Web>, Query(q): Query<InsightsQuery>) -> ApiResult<Insights> {
    let period = period(&q)?;
    // As events write their times: they are compared as text.
    let (from, to) = (period.from.to_rfc3339(), period.to.to_rfc3339());
    let span = Span {
        repo: project(q.project.as_deref())?,
        from: &from,
        to: &to,
    };
    let store = &web.svc.store;
    let work = Work::count(&store.moved(span)?, period);
    let agents = store.agent_costs(span)?;
    Ok(Json(Insights {
        cost: cost(store, &agents, &work.cancelled)?,
        work,
        agents: agents.into_iter().map(Agent::from).collect(),
        costly: costly(&web, span)?,
    }))
}

fn cost(store: &Store, agents: &[AgentCost], cancelled: &[i64]) -> anyhow::Result<Cost> {
    let mut cost = Cost::default();
    for agent in agents {
        cost.usd += agent.usd;
        cost.sessions += agent.sessions;
        cost.unpriced += agent.unpriced;
    }
    for &ticket in cancelled {
        cost.cancelled_usd += store.ticket_cost_summary(ticket)?.total_cost_usd;
    }
    Ok(cost)
}

fn costly(web: &Web, span: Span<'_>) -> Result<Vec<Costly>, ApiError> {
    let github = web.svc.settings.daemon.github_url();
    let mut costly = Vec::new();
    for (id, usd) in web.svc.store.costliest(span, COSTLY)? {
        let Some(ticket) = web.svc.store.get(id)? else {
            continue;
        };
        costly.push(Costly {
            ticket_id: id,
            reference: ticket.reference(),
            url: pr_url(&ticket, &github).unwrap_or_else(|| issue_url(&web.svc, &ticket, &github)),
            title: ticket.title,
            usd,
        });
    }
    Ok(costly)
}
