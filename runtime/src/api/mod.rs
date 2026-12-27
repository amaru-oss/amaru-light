//! The HTTP API, `openapi/runtime.yaml` of the contracts. It serves
//! `GET /v1/health` only.

use crate::domain::{Health, Phase};
use axum::{Json, Router, extract::State, routing::get};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::sync::Arc;

/// Asks for the health of this moment.
pub type HealthSource = Arc<dyn Fn() -> Health + Send + Sync>;

pub fn router(health: HealthSource) -> Router {
    Router::new()
        .route("/v1/health", get(get_health))
        .with_state(health)
}

/// `schemas/runtime/Health.json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthAnswer {
    status: Status,
    runtime_version: &'static str,
    started_at: DateTime<Utc>,
    uptime_seconds: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Ok,
    Starting,
    Stopping,
}

async fn get_health(State(health): State<HealthSource>) -> Json<HealthAnswer> {
    let now = health();
    Json(HealthAnswer {
        status: match now.phase {
            Phase::Starting => Status::Starting,
            Phase::Ok => Status::Ok,
            Phase::Stopping => Status::Stopping,
        },
        runtime_version: env!("CARGO_PKG_VERSION"),
        started_at: now.started_at,
        uptime_seconds: now.uptime.as_secs(),
    })
}
