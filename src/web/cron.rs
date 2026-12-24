//! Cron jobs under `/api/cron`: create, list, update, delete, trigger and
//! browse their execution logs.

use super::{
    Web,
    api::{ApiError, ApiResult},
};
use crate::{
    cron::JobType,
    db::{CronJob, CronJobSpec, CronLog},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_LOGS: i64 = 200;

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/cron", get(list).post(create))
        .route("/api/cron/{id}", get(show).put(update).delete(delete))
        .route("/api/cron/{id}/run", post(trigger))
        .route("/api/cron/{id}/logs", get(logs))
}

fn not_found(id: i64) -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, format!("no cron job {id}"))
}

fn found(web: &Web, id: i64) -> Result<CronJob, ApiError> {
    web.svc.store.cron_job(id)?.ok_or_else(|| not_found(id))
}

fn reject(message: &str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn config_str<'a>(spec: &'a CronJobSpec, key: &str) -> &'a str {
    spec.config
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
}

/// `before` is the job the spec changes, if any.
fn validate(spec: &CronJobSpec, before: Option<&CronJob>) -> Result<(), ApiError> {
    if spec.name.trim().is_empty() {
        return Err(reject("name must not be blank"));
    }
    if spec.schedule.split_whitespace().count() != 5 {
        return Err(reject("schedule must be a 5-field cron expression"));
    }
    let Some(job_type) = JobType::parse(&spec.job_type) else {
        // One saved when any type was taken can still be paused.
        if !spec.enabled && before.is_some_and(|job| job.job_type == spec.job_type) {
            return Ok(());
        }
        return Err(reject("type must be 'shell' or 'session'"));
    };
    match job_type {
        JobType::Shell if config_str(spec, "command").is_empty() => {
            Err(reject("shell jobs need a config.command"))
        }
        JobType::Session if config_str(spec, "prompt").is_empty() => {
            Err(reject("session jobs need a config.prompt"))
        }
        JobType::Session if config_str(spec, "repo").is_empty() => {
            Err(reject("session jobs need a config.repo"))
        }
        JobType::Shell | JobType::Session => Ok(()),
    }
}

/// The job with when it runs next, if it is enabled.
fn scheduled(mut job: CronJob) -> CronJob {
    job.next_run = job
        .enabled
        .then(|| crate::cron::next_run(&job.schedule, &chrono::Utc::now()))
        .flatten()
        .map(|at| at.to_rfc3339());
    job
}

async fn list(State(web): State<Web>) -> ApiResult<Vec<CronJob>> {
    let jobs = web.svc.store.cron_jobs()?;
    Ok(Json(jobs.into_iter().map(scheduled).collect()))
}

async fn show(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<CronJob> {
    Ok(Json(scheduled(found(&web, id)?)))
}

async fn create(
    State(web): State<Web>,
    Json(spec): Json<CronJobSpec>,
) -> Result<(StatusCode, Json<CronJob>), ApiError> {
    validate(&spec, None)?;
    let job = web
        .svc
        .store
        .create_cron_job(&spec)
        .map_err(|e| ApiError::rejected(&e))?;
    Ok((StatusCode::CREATED, Json(scheduled(job))))
}

async fn update(
    State(web): State<Web>,
    Path(id): Path<i64>,
    Json(spec): Json<CronJobSpec>,
) -> ApiResult<CronJob> {
    let before = found(&web, id)?;
    validate(&spec, Some(&before))?;
    web.svc
        .store
        .update_cron_job(id, &spec)
        .map(|job| Json(scheduled(job)))
        .map_err(|e| ApiError::rejected(&e))
}

async fn delete(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<Value> {
    found(&web, id)?;
    web.svc.store.delete_cron_job(id)?;
    Ok(Json(json!({ "deleted": id })))
}

async fn trigger(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<Value> {
    let job = found(&web, id)?;
    let svc = std::sync::Arc::clone(&web.svc);
    tokio::spawn(async move {
        if let Err(e) = crate::cron::run_job_now(&svc, &job).await {
            crate::scheduler::log(&format!("cron: manual run of '{}' failed: {e:#}", job.name));
        }
    });
    Ok(Json(json!({ "triggered": id })))
}

#[derive(Debug, Default, Deserialize)]
struct LogsQuery {
    limit: Option<i64>,
}

async fn logs(
    State(web): State<Web>,
    Path(id): Path<i64>,
    Query(q): Query<LogsQuery>,
) -> ApiResult<Vec<CronLog>> {
    found(&web, id)?;
    let limit = q.limit.unwrap_or(50).clamp(1, MAX_LOGS);
    Ok(Json(web.svc.store.cron_logs(id, limit)?))
}
