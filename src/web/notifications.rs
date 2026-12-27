//! The notifications under `/api/notifications`: what the user should know, and
//! what they read of it. Everyone who uses the page shares the read state.

use super::{
    Web,
    api::{ApiError, ApiResult},
};
use crate::db::{Notification, NotificationFilter};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Notifications returned at most by one request.
const MAX_NOTIFICATIONS: i64 = 200;

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/notifications", get(list))
        .route("/api/notifications/read", post(read_all))
        .route("/api/notifications/{id}/read", post(read))
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    filter: NotificationFilter,
    before: Option<i64>,
    limit: Option<i64>,
}

/// The newest notifications; `next_before` asks for older. `unread` counts all
/// of them, whatever the filter.
async fn list(State(web): State<Web>, Query(q): Query<ListQuery>) -> ApiResult<Value> {
    let store = &web.svc.store;
    let limit = q.limit.unwrap_or(50).clamp(1, MAX_NOTIFICATIONS);
    let found = store.notifications(q.filter, q.before, limit)?;
    let full = i64::try_from(found.len()).is_ok_and(|n| n == limit);
    let next_before = found.last().filter(|_| full).map(|n| n.id);
    let unread = store.unread_notifications()?;
    Ok(Json(json!({
        "notifications": found, "next_before": next_before, "unread": unread,
    })))
}

async fn read(State(web): State<Web>, Path(id): Path<i64>) -> ApiResult<Notification> {
    let found = web.svc.store.read_notification(id)?;
    found.map(Json).ok_or_else(|| {
        let message = format!("no notification {id}");
        ApiError::new(StatusCode::NOT_FOUND, message)
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadAll {
    /// The newest notification the user saw: later ones stay unread.
    up_to: i64,
}

async fn read_all(State(web): State<Web>, Json(body): Json<ReadAll>) -> ApiResult<Value> {
    let store = &web.svc.store;
    store.read_notifications(body.up_to)?;
    Ok(Json(json!({ "unread": store.unread_notifications()? })))
}
