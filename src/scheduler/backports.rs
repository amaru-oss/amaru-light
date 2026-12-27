//! Claiming the backports that labels ask for on merged pull requests
//! (`backport` in a project).

use super::{
    Intake, Scheduler, log,
    reviews::{before, now, skipped},
};
use crate::{
    db::NewBackport,
    forge::Pull,
    lifecycle::Services,
    settings::ProjectSettings,
    ticket::{Kind, Origin},
};
use anyhow::Result;

/// Since when `project` takes merged pull requests, starting now when it did not:
/// an old label must not bring back the pull requests of years. `None` when it
/// takes none.
fn since(svc: &Services, project: &ProjectSettings) -> Result<Option<String>> {
    let kept = svc.store.backports_since(&project.repo)?;
    let since = match (project.backport.enabled, &kept) {
        (true, Some(_)) | (false, None) => return Ok(kept),
        (true, None) => Some(now()),
        (false, Some(_)) => None,
    };
    svc.store
        .set_backports_since(&project.repo, since.as_deref())?;
    Ok(since)
}

/// The branches to put `pull` on: those its labels name, once it merged.
fn wanted(project: &ProjectSettings, pull: &Pull, since: &str) -> Vec<String> {
    let merged = pull.merged.as_ref();
    if merged.is_none_or(|m| before(&m.at, since)) || skipped(project, &pull.labels) {
        return Vec::new();
    }
    let mut branches = project.backport.branches(&pull.labels);
    branches.retain(|b| *b != pull.base_ref);
    branches
}

impl Scheduler {
    /// Claim the backports that merged pull requests ask for. One request a poll
    /// for each project that takes them, which GitHub answers from its cache while
    /// nothing changed.
    pub(super) async fn claim_backports(&self) -> Result<()> {
        if self.intake != Intake::Autonomous {
            return Ok(());
        }
        let svc = self.svc();
        for project in &svc.settings.projects {
            // Before anything can fail: what merges from here on counts.
            let Some(since) = since(&svc, project)? else {
                continue;
            };
            match svc.forge.closed_pulls(&project.repo).await {
                Ok(pulls) => claim_pulls(&svc, project, pulls, &since)?,
                Err(e) => log(&format!(
                    "{}: cannot list merged pull requests: {e:#}",
                    project.repo
                )),
            }
        }
        Ok(())
    }
}

/// Claim one ticket for each branch that one of `pulls` goes to, those that
/// merged first before the others. A label asks once: whatever became of its
/// ticket, only a person starts another.
fn claim_pulls(
    svc: &Services,
    project: &ProjectSettings,
    mut pulls: Vec<Pull>,
    since: &str,
) -> Result<()> {
    pulls.sort_by(|a, b| {
        let at = |p: &Pull| p.merged.as_ref().map(|m| m.at.clone());
        at(a).cmp(&at(b))
    });
    for pull in &pulls {
        for onto in wanted(project, pull, since) {
            let kind = Kind::Backport(onto.clone());
            if svc.store.had_ticket(&project.repo, &kind, pull.number)? {
                continue;
            }
            let new = NewBackport {
                repo: &project.repo,
                pull,
                onto: &onto,
                origin: Origin::Autonomous,
            };
            if let Some(ticket) = svc.store.claim_backport(&new)? {
                log(&format!("backporting {}", ticket.reference()));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
