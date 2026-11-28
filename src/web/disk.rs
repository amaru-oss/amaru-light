//! The worktrees on disk under `/api/worktrees`: what takes the space, and
//! the cleanup `amaru clean` does.

use super::{
    Web,
    api::{ApiError, ApiResult},
};
use crate::cleanup::{self, Sweep};
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/worktrees", get(list))
        .route("/api/worktrees/clean", post(clean))
}

/// Every worktree with its size and ticket, and the disk they are on.
async fn list(State(web): State<Web>) -> ApiResult<Value> {
    let worktrees = cleanup::survey(&web.svc).await?;
    let total: u64 = worktrees.iter().map(|w| w.bytes).sum();
    let disk = cleanup::disk(&web.svc)
        .await
        .map(|(size, free)| json!({ "size_bytes": size, "free_bytes": free }));
    Ok(Json(json!({
        "worktrees": worktrees,
        "total_bytes": total,
        "disk": disk,
    })))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CleanBody {
    /// Also delete the worktrees of blocked tickets.
    blocked: bool,
}

/// Delete the worktrees no unfinished ticket uses, as `amaru clean` does.
async fn clean(State(web): State<Web>, body: Option<Json<CleanBody>>) -> ApiResult<Value> {
    let options = Sweep {
        blocked: body.unwrap_or_default().blocked,
        ..Sweep::default()
    };
    let all = cleanup::sweep(&web.svc, &options)
        .await
        .map_err(|e| ApiError::rejected(&e))?;
    let (failed, deleted): (Vec<_>, Vec<_>) = all.into_iter().partition(|r| r.error.is_some());
    let freed: u64 = deleted.iter().map(|r| r.bytes).sum();
    for r in &deleted {
        let size = cleanup::human(r.bytes);
        crate::scheduler::log(&format!(
            "web: removed the worktree {} ({size})",
            r.path.display()
        ));
    }
    Ok(Json(json!({
        "deleted": deleted,
        "failed": failed,
        "freed_bytes": freed,
    })))
}
