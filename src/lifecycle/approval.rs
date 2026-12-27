//! What the reviewers of a pull request decided, and the notes they left in
//! their approvals.
//!
//! A reviewer who approves asks for nothing: the text and the line comments of
//! an approval start no review round. They are kept as possible follow-ups, and
//! a person says what becomes of each (`actions::fix_follow_up` and the others).
//! One that a person asks to fix is feedback for the agent from then on.
//!
//! A dismissed review is treated the same, whoever dismissed it: GitHub does not
//! tell what it said, and an approval that a push dismissed must not start the
//! round that its reviewer did not ask for.

use super::Services;
use crate::{
    db::{FollowUp, FollowUpStatus},
    forge::{Feedback, PullRequest, Submitted, Verdict},
    settings::ProjectSettings,
    ticket::{Decided, Goal, ReviewDecision, Ticket},
};
use anyhow::Result;
use serde_json::json;
use std::collections::BTreeMap;

/// The decision of `reviewers`, from the latest approval or request for changes
/// of each: `reviews` are the oldest first. A remark changes nothing, and once a
/// review is dismissed its author has decided nothing. `head` is the newest
/// commit.
pub(super) fn decided(reviewers: &[String], reviews: &[Submitted], head: &str) -> ReviewDecision {
    let mut latest: BTreeMap<String, &Submitted> = BTreeMap::new();
    for review in reviews {
        let author = review.author.to_lowercase();
        if !reviewers.iter().any(|r| r.eq_ignore_ascii_case(&author)) {
            continue;
        }
        if review.dismissed {
            latest.remove(&author);
        } else if review.verdict != Verdict::Comment {
            latest.insert(author, review);
        }
    }
    let verdict = if latest.is_empty() {
        Decided::Waiting
    } else if latest.values().all(|r| r.verdict == Verdict::Approve) {
        Decided::Approved
    } else {
        Decided::ChangesRequested
    };
    ReviewDecision {
        verdict,
        outdated: verdict == Decided::Approved && latest.values().all(|r| r.commit != head),
    }
}

/// Keep what the reviewers decided on the ticket, with an event when it changed.
pub(super) fn note_decision(
    svc: &Services,
    ticket: &mut Ticket,
    decision: ReviewDecision,
) -> Result<()> {
    let before = ticket.decision.unwrap_or_default();
    if before == decision {
        return Ok(());
    }
    let payload = json!({ "from": before.verdict, "to": decision.verdict,
        "outdated": decision.outdated });
    ticket.decision = Some(decision);
    svc.store
        .save_with_event(ticket, None, "REVIEW_DECISION", &payload)
}

/// Keep the notes of approvals as possible follow-ups of the ticket.
pub(super) fn keep_notes(svc: &Services, ticket: &Ticket, notes: &[Feedback]) -> Result<()> {
    if notes.is_empty() {
        return Ok(());
    }
    let new = svc.store.together(|| {
        let new = svc.store.add_follow_ups(ticket.id, notes)?;
        if !new.is_empty() {
            let payload = json!({ "feedback": new });
            svc.store.event(ticket.id, "FOLLOW_UPS_KEPT", &payload)?;
        }
        Ok(new)
    })?;
    if !new.is_empty() {
        crate::scheduler::log(&format!(
            "{}: kept notes that ask for no change as possible follow-ups: {}",
            ticket.reference(),
            new.join(", ")
        ));
    }
    Ok(())
}

/// Take what is a follow-up of the ticket already out of `all`, and give back
/// what a person asked to fix of it. A follow-up stays one when its approval is
/// dismissed, as branch protection does at each push: it reads as a remark then.
pub(super) fn asked_to_fix(
    ticket: &Ticket,
    follow_ups: Vec<FollowUp>,
    all: &mut Vec<Feedback>,
) -> Vec<Feedback> {
    let mut asked = Vec::new();
    for FollowUp {
        feedback, status, ..
    } in follow_ups
    {
        let at = all.iter().position(|f| f.id == feedback.id);
        // As it reads now, unless it was deleted meanwhile.
        let now = at.map(|i| all.remove(i));
        if status == FollowUpStatus::Fix && !ticket.handled_feedback.contains(&feedback.id) {
            asked.push(Feedback {
                review: feedback.review,
                ..now.unwrap_or(feedback)
            });
        }
    }
    asked
}

/// Keep the notes of the approvals of a pull request that just merged: a
/// reviewer often approves and merges before the next poll reads the review.
/// The ticket ends whatever happens here. At most five calls to GitHub, once.
pub async fn keep_last_notes(svc: &Services, ticket: &Ticket, pr: &PullRequest) {
    let Some(project) = svc.settings.project(&ticket.repo) else {
        return;
    };
    if ticket.goal() != Goal::Implement {
        return;
    }
    crate::scheduler::log_err(
        Box::pin(last_notes(svc, project, ticket, pr)).await,
        &format!("{}: cannot read its last reviews", ticket.reference()),
    );
}

async fn last_notes(
    svc: &Services,
    project: &ProjectSettings,
    ticket: &Ticket,
    pr: &PullRequest,
) -> Result<()> {
    let pending = super::review::pending(svc, project, ticket, pr).await?;
    keep_notes(svc, ticket, &pending.notes)
}

#[cfg(test)]
mod tests;
