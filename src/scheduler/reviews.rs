//! Claiming the pull requests that people open, to review them
//! (`pr_review` in a project).

use super::{Intake, Scheduler, log};
use crate::{
    db::NewReviewTicket,
    forge::Pull,
    lifecycle::{Services, asked_again},
    settings::ProjectSettings,
    ticket::{Kind, Origin},
};
use anyhow::Result;

/// Since when `project` takes every pull request people open, starting now
/// when it did not. `None` when labels or review requests choose them: whoever
/// sets one asks for the review of that pull request, however old it is.
fn since(svc: &Services, project: &ProjectSettings) -> Result<Option<String>> {
    let kept = svc.store.reviews_since(&project.repo)?;
    let wanted = project.pr_review.enabled && !project.pr_review.chosen();
    let since = match (wanted, &kept) {
        (true, Some(_)) => return Ok(kept),
        (true, None) => Some(now()),
        (false, None) => return Ok(None),
        (false, Some(_)) => None,
    };
    svc.store
        .set_reviews_since(&project.repo, since.as_deref())?;
    Ok(since)
}

/// To the second, as GitHub writes when a pull request was opened: one opened
/// later in this second must not read as older.
pub(super) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Whether `at`, a time as GitHub writes it, is before `since`. One that does
/// not read as a time is not.
pub(super) fn before(at: &str, since: &str) -> bool {
    let read = |t| chrono::DateTime::parse_from_rfc3339(t).ok();
    read(at)
        .zip(read(since))
        .is_some_and(|(at, since)| at < since)
}

/// Whether one of `labels` keeps the project from claiming anything.
pub(super) fn skipped(project: &ProjectSettings, labels: &[String]) -> bool {
    let skip = &project.intake.skip_labels;
    let skips = |l: &String| skip.iter().any(|s| s.eq_ignore_ascii_case(l));
    labels.iter().any(skips)
}

/// Whether the project's settings ask for a review of `pull` as it is now.
fn asks_for_review(
    svc: &Services,
    project: &ProjectSettings,
    pull: &Pull,
    since: Option<&str>,
) -> bool {
    let bot = svc.settings.daemon.bot_login.as_deref();
    pull.open
        && !pull.draft
        && !bot.is_some_and(|b| pull.author.eq_ignore_ascii_case(b))
        && !skipped(project, &pull.labels)
        && project
            .pr_review
            .wants(&pull.labels, &pull.requested_reviewers)
        && !since.is_some_and(|since| before(&pull.created_at, since))
}

impl Scheduler {
    /// Claim the pull requests to review. One request a poll for each project
    /// that reviews, which GitHub answers from its cache while nothing changed.
    pub(super) async fn claim_reviews(&self) -> Result<()> {
        if self.intake != Intake::Autonomous {
            return Ok(());
        }
        let svc = self.svc();
        for project in &svc.settings.projects {
            // Before anything can fail: what is opened from here on counts.
            let since = since(&svc, project)?;
            if !project.pr_review.enabled || !self.can_review(project) {
                continue;
            }
            match svc.forge.open_pulls(&project.repo).await {
                Ok(pulls) => claim_pulls(&svc, project, pulls, since.as_deref()).await?,
                Err(e) => log(&format!(
                    "{}: cannot list pull requests: {e:#}",
                    project.repo
                )),
            }
        }
        Ok(())
    }
}

/// Let go of the reviewed pull requests that may be reviewed anew. `pulls` are
/// those that ask for a review now.
async fn release_reviewed(svc: &Services, repo: &str, pulls: &[Pull]) -> Result<()> {
    for ticket in svc.store.held(repo, &Kind::PullRequest)? {
        let free = match pulls.iter().find(|p| p.number == ticket.number) {
            None => true,
            Some(pull) => match asked_again(svc, &ticket, &pull.requested_reviewers).await {
                Ok(asked) => asked,
                Err(e) => {
                    // The request stays, so the next poll looks again.
                    let what = "cannot tell whether another review was requested";
                    log(&format!("{}: {what}: {e:#}", ticket.reference()));
                    false
                }
            },
        };
        if free {
            svc.store.release_held(ticket.id)?;
        }
    }
    Ok(())
}

/// Claim what of `pulls`, all the open ones, asks for a review, oldest first.
/// One that was reviewed is held until it stops asking (its label or the review
/// request goes, it is a draft again, or it closes) or until someone asks the
/// bot's account for another review: asking anew then reviews it anew.
async fn claim_pulls(
    svc: &Services,
    project: &ProjectSettings,
    mut pulls: Vec<Pull>,
    since: Option<&str>,
) -> Result<()> {
    let repo = &project.repo;
    pulls.retain(|p| asks_for_review(svc, project, p, since));
    pulls.sort_by_key(|p| p.number);
    release_reviewed(svc, repo, &pulls).await?;
    for pull in &pulls {
        if svc.store.is_held(repo, &Kind::PullRequest, pull.number)? {
            continue;
        }
        // Not claimed when a ticket opened it or works on it.
        let new = NewReviewTicket {
            repo,
            pull,
            origin: Origin::Autonomous,
        };
        if let Some(ticket) = svc.store.claim_review(&new)? {
            log(&format!("reviewing {}", ticket.reference()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
