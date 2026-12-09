//! System steps: the daemon's own pipeline steps, run as workflow steps.
//!
//! Each one calls the step the built-in pipeline runs, and turns the state
//! that step returns into an outcome. Their loops stay theirs: checks still
//! go back to the agent to fix, up to the project's fix rounds.

use super::Exec;
use crate::{
    lifecycle::{Job, analyze::ANALYSIS_FILE, blocked},
    settings::SelfReview,
    ticket::State,
    workflow::{
        model::SystemAction,
        plan::{Outcome, OutcomeKind},
    },
};
use anyhow::Result;
use serde_json::json;

/// How many times publishing may send the branch back to the checks.
const MAX_PUBLISH_ROUNDS: u32 = 5;

fn ended(outputs: &[(&str, serde_json::Value)]) -> Exec {
    let mut outcome = Outcome::of(OutcomeKind::Completed);
    for (key, value) in outputs {
        outcome.outputs.insert((*key).to_owned(), value.clone());
    }
    Exec::Ended(Box::new(outcome))
}

impl Job<'_> {
    pub(super) async fn system_step(&mut self, action: SystemAction) -> Result<Exec> {
        if action != SystemAction::AwaitReview && self.wants_guidance_turn()? {
            Box::pin(self.follow_guidance()).await?;
        }
        match action {
            SystemAction::RunChecks => Box::pin(self.checks_until_green()).await,
            SystemAction::SelfReview => Box::pin(self.review_step()).await,
            SystemAction::Publish => Box::pin(self.publish_step()).await,
            SystemAction::AwaitReview => Ok(Exec::Wait),
            SystemAction::AddressReview => Box::pin(self.address_step()).await,
            SystemAction::PostAnalysis => Box::pin(self.post_analysis()).await,
            SystemAction::CherryPick => self.cherry_pick_step().await,
        }
    }

    /// Run the checks, with the agent fixing failures, until they pass.
    async fn checks_until_green(&mut self) -> Result<Exec> {
        loop {
            self.ticket.state = State::Checking;
            let next = Box::pin(self.check()).await?;
            self.save()?;
            if next != State::Checking {
                return Ok(ended(&[("passed", json!(true))]));
            }
            if self.worker == Some(false) {
                // The agent fixes the failure once the ticket has a slot.
                return Ok(Exec::Yield);
            }
        }
    }

    /// A second look at the change, as the project's `review.self` says.
    async fn review_step(&mut self) -> Result<Exec> {
        if self.project.review.self_review == SelfReview::Off || self.ticket.self_reviewed {
            return Ok(ended(&[("changed", json!(false))]));
        }
        let next = Box::pin(self.self_review()).await?;
        if next == State::Checking {
            Box::pin(self.checks_until_green()).await?;
            return Ok(ended(&[("changed", json!(true))]));
        }
        Ok(ended(&[("changed", json!(false))]))
    }

    /// Push and open or update the pull request. A branch the push
    /// preparation changed goes through the checks again first.
    async fn publish_step(&mut self) -> Result<Exec> {
        for _ in 0..MAX_PUBLISH_ROUNDS {
            self.ticket.state = State::Publishing;
            match Box::pin(self.publish()).await? {
                State::Checking => {
                    if let Exec::Yield = Box::pin(self.checks_until_green()).await? {
                        return Ok(Exec::Yield);
                    }
                }
                _ => {
                    let pr = self.ticket.pr_number;
                    return Ok(ended(&[("pull_request", json!(pr))]));
                }
            }
        }
        Err(blocked("the branch kept changing on the way to the push"))
    }

    /// Answer review feedback in the ticket's session.
    async fn address_step(&mut self) -> Result<Exec> {
        let next = Box::pin(self.address_review()).await?;
        if next == State::AwaitingReview && !self.pending_guidance()?.is_empty() {
            Box::pin(self.follow_guidance()).await?;
        }
        Ok(ended(&[]))
    }

    /// Cherry-pick a merged PR onto the ticket's branch. Uses the merge
    /// commit when available, falls back to fetching `refs/pull/N/head`.
    async fn cherry_pick_step(&mut self) -> Result<Exec> {
        use crate::worktree::CherryPickResult;

        let source_pr = self.ticket.source_pr.ok_or_else(|| {
            crate::lifecycle::blocked("the ticket has no source PR to cherry-pick from")
        })?;
        let worktree = self.worktree()?;
        let pr = self.svc.forge.pr(&self.ticket.repo, source_pr).await?;
        let result = self.do_cherry_pick(&worktree, source_pr, &pr).await?;
        match result {
            CherryPickResult::Clean => self.log("cherry-pick applied cleanly"),
            CherryPickResult::Conflict => {
                self.log("cherry-pick has conflicts; the agent will resolve them");
            }
            CherryPickResult::Empty => {
                self.log("already on the target branch; nothing to backport");
            }
        }
        let conflicts = result == CherryPickResult::Conflict;
        Ok(ended(&[("has_conflicts", json!(conflicts))]))
    }

    async fn do_cherry_pick(
        &mut self,
        worktree: &std::path::Path,
        source_pr: u64,
        pr: &crate::forge::PullRequest,
    ) -> Result<crate::worktree::CherryPickResult> {
        if let Some(ref sha) = pr.merge_commit_sha {
            self.log(&format!(
                "cherry-picking PR #{source_pr} merge commit {sha}"
            ));
            return self.svc.workspace.cherry_pick(worktree, sha).await;
        }
        let refspec = format!("refs/pull/{source_pr}/head");
        self.log(&format!(
            "fetching {refspec} and cherry-picking {}",
            pr.head_sha
        ));
        self.svc.workspace.fetch_ref(worktree, &refspec).await?;
        self.svc.workspace.cherry_pick(worktree, &pr.head_sha).await
    }

    /// Post what the agent steps found on the issue.
    async fn post_analysis(&mut self) -> Result<Exec> {
        let worktree = self.worktree()?;
        let file = std::fs::read_to_string(worktree.join(ANALYSIS_FILE)).unwrap_or_default();
        let text = if file.trim().is_empty() {
            self.ticket.summary.clone().unwrap_or_default()
        } else {
            file
        };
        if text.trim().is_empty() {
            return Err(blocked(
                "there is no analysis to post: no agent step wrote one",
            ));
        }
        let body = format!("Amaru's analysis of this issue:\n\n{}", text.trim());
        let (repo, number) = (self.ticket.repo.clone(), self.ticket.number);
        self.svc.source.comment(&repo, number, &body).await?;
        Ok(ended(&[]))
    }
}
