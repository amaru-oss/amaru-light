//! Marketplaces under `/api/marketplaces`, and what a repository would offer
//! under `/api/marketplace-previews`. Adding one installs nothing.

use super::{
    Web,
    api::{ApiError, ApiResult},
    plugins,
    roles::{cleaned, not_found},
};
use crate::{
    lifecycle::Services,
    plugins::{
        Approval,
        market::{self, Index, Marketplace, Offer},
    },
    scheduler::log,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// How old what the page shows of a marketplace may be, in minutes.
const FRESH_MINUTES: i64 = 60;
/// How long the first read of a marketplace may take, in minutes. After that,
/// the daemon must have stopped during it.
const FIRST_READ_MINUTES: i64 = 5;

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/api/marketplaces", get(all).post(add))
        .route("/api/marketplace-previews", post(preview))
        .route("/api/marketplaces/{owner}/{name}", delete(remove))
        .route("/api/marketplaces/{owner}/{name}/refreshes", post(refresh))
        .route(
            "/api/marketplaces/{owner}/{name}/plugins/{id}",
            post(install),
        )
}

fn found(web: &Web, repo: &str) -> Result<Marketplace, ApiError> {
    let found = web.svc.store.marketplace(repo)?;
    found.ok_or_else(|| not_found("marketplace", repo))
}

/// Read a marketplace and keep what came of it.
async fn read(svc: &Services, repo: &str) -> anyhow::Result<()> {
    let read = market::read(svc.forge.as_ref(), repo).await;
    let read = read.map_err(|e| format!("{e:#}"));
    svc.store.marketplace_read(repo, &read)
}

/// Read again what was last read a while ago, in the background: the page is
/// told when it changed.
fn read_old_ones(svc: &Arc<Services>) -> anyhow::Result<()> {
    let ago = |minutes| (chrono::Utc::now() - chrono::TimeDelta::minutes(minutes)).to_rfc3339();
    let old = svc
        .store
        .marketplaces_to_read(&ago(FRESH_MINUTES), &ago(FIRST_READ_MINUTES))?;
    for repo in old {
        let svc = Arc::clone(svc);
        tokio::spawn(async move {
            if let Err(e) = read(&svc, &repo).await {
                log(&format!("plugins: cannot keep the index of {repo}: {e:#}"));
            }
        });
    }
    Ok(())
}

async fn all(State(web): State<Web>) -> ApiResult<Vec<Marketplace>> {
    read_old_ones(&web.svc)?;
    Ok(Json(web.svc.store.marketplaces()?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    /// `owner/name`, or its address.
    repo: String,
}

impl Named {
    /// The repository, and the index it has now.
    async fn read(&self, web: &Web) -> Result<(String, Index), ApiError> {
        let address = web.svc.settings.daemon.github_url();
        let repo = cleaned(market::repository(&self.repo, &address))?;
        let index = cleaned(market::read(web.svc.forge.as_ref(), &repo).await)?;
        Ok((repo, index))
    }
}

/// What a repository would offer. A `POST`, although it changes nothing: each
/// one costs a call to GitHub, which another site's page must not cause.
async fn preview(State(web): State<Web>, Json(named): Json<Named>) -> ApiResult<Value> {
    let (repo, index) = named.read(&web).await?;
    Ok(Json(json!({
        "repo": repo, "plugins": index.plugins, "problems": index.problems
    })))
}

async fn add(State(web): State<Web>, Json(named): Json<Named>) -> ApiResult<Marketplace> {
    let (repo, index) = named.read(&web).await?;
    cleaned(web.svc.store.add_marketplace(&repo, &index))?;
    log(&format!("plugins: added the marketplace {repo}"));
    Ok(Json(found(&web, &repo)?))
}

async fn refresh(
    State(web): State<Web>,
    Path((owner, name)): Path<(String, String)>,
) -> ApiResult<Marketplace> {
    let repo = found(&web, &format!("{owner}/{name}"))?.repo;
    read(&web.svc, &repo).await?;
    Ok(Json(found(&web, &repo)?))
}

async fn remove(
    State(web): State<Web>,
    Path((owner, name)): Path<(String, String)>,
) -> ApiResult<Value> {
    let repo = found(&web, &format!("{owner}/{name}"))?.repo;
    web.svc.store.remove_marketplace(&repo)?;
    log(&format!("plugins: removed the marketplace {repo}"));
    Ok(Json(json!({ "deleted": repo })))
}

/// What a person was shown of a plugin, and lets it use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approved {
    digest: String,
    approval: Approval,
}

impl Approved {
    /// The offer the person saw, unless the marketplace changed since.
    fn offer(&self, from: Marketplace, id: &str) -> Result<Offer, ApiError> {
        let mut offers = from.index.plugins.into_iter();
        let offer = offers
            .find(|o| o.manifest.id == id)
            .ok_or_else(|| not_found("plugin", &format!("{id} in {}", from.repo)))?;
        if offer.digest != self.digest {
            let why = format!(
                "{} offers another file for {id} now: look at it again",
                from.repo
            );
            return Err(ApiError::new(StatusCode::CONFLICT, why));
        }
        Ok(offer)
    }
}

/// Install the version of a plugin that a marketplace offers.
async fn install(
    State(web): State<Web>,
    Path((owner, name, id)): Path<(String, String, String)>,
    Json(approved): Json<Approved>,
) -> ApiResult<Value> {
    let from = found(&web, &format!("{owner}/{name}"))?;
    let repo = from.repo.clone();
    let offer = approved.offer(from, &id)?;
    let manifest = &offer.manifest;
    let approval = cleaned(approved.approval.clean(manifest))?;
    let file = cleaned(market::download(web.svc.forge.as_ref(), &repo, &offer).await)?;
    plugins::loads(&web, &file).await?;
    let store = &web.svc.store;
    let added = store.together(|| {
        store.add_plugin(manifest, &file, &repo)?;
        store.approve_plugin(&id, &manifest.version, &approval)?;
        store.plugin(&id)
    });
    let added = cleaned(added)?.ok_or_else(|| not_found("plugin", &id))?;
    plugins::installed(manifest, &repo);
    Ok(Json(plugins::view(&web, &added)?))
}
