//! What is served. Runtime has no sign-in yet, so that is only what the
//! contract lets anyone call.

use super::Api;
use crate::domain::Phase;
use amaru_contracts::types::{RuntimeHealth, RuntimeHealthStatus};
use axum::{
    Json,
    extract::State,
    routing::{MethodRouter, get},
};
use std::sync::Arc;

/// One operation of the contract, and what does it.
pub struct Operation {
    /// Its `operationId`.
    pub id: &'static str,
    pub path: &'static str,
    pub handler: MethodRouter<Arc<Api>>,
}

pub fn all() -> Vec<Operation> {
    vec![Operation {
        id: "getRuntimeHealth",
        path: "/health",
        handler: get(get_health),
    }]
}

async fn get_health(State(api): State<Arc<Api>>) -> Json<RuntimeHealth> {
    let now = (api.health)();
    Json(RuntimeHealth {
        status: match now.phase {
            Phase::Starting => RuntimeHealthStatus::Starting,
            Phase::Ok => RuntimeHealthStatus::Ok,
            Phase::Stopping => RuntimeHealthStatus::Stopping,
        },
        runtime_version: env!("CARGO_PKG_VERSION").to_owned(),
        started_at: now.started_at.to_rfc3339().into(),
        uptime_seconds: i64::try_from(now.uptime.as_secs()).unwrap_or(i64::MAX),
    })
}
