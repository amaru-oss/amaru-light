//! Watching the pull request and acting on the feedback it receives.

use super::{Job, Services, StepEnd, WORKING_LABEL, blocked, turn::Session};
use crate::{
    forge::{Feedback, FeedbackKind, PullRequest, Target},
    settings::ProjectSettings,
    ticket::{Kind, ReviewRound, State, Ticket},
};
use anyhow::{Context, Result};
use serde_json::json;

/// Feedback the agent should act on: from an allowed reviewer or a failing
/// check, and not handled before.
fn actionable(
    project: &ProjectSettings,
    bot: Option<&str>,
    ticket: &Ticket,
    all: Vec<Feedback>,
) -> Vec<Feedback> {
    let review = &project.review;
    all.into_iter()
        .filter(|f| !ticket.handled_feedback.contains(&f.id))
        .filter(|f| bot.is_none_or(|b| !f.author.eq_ignore_ascii_case(b)))
        .filter(|f| match f.kind {
            FeedbackKind::FailedCheck => review.fix_ci,
            FeedbackKind::Conflict => review.respond,
            _ => {
                review.respond
                    && review
                        .reviewers
                        .iter()
                        .any(|r| r.eq_ignore_ascii_case(&f.author))
            }
        })
        .collect()
}

fn describe(feedback: &[Feedback]) -> String {
    feedback
        .iter()
        .map(|f| {
            let place = match (&f.path, f.line) {
                (Some(path), Some(line)) => format!(" on {path}:{line}"),
                (Some(path), None) => format!(" on {path}"),
                _ => String::new(),
            };
            format!(
                "- id `{}` ({:?} by {}{place}):\n  {}",
                f.id,
                f.kind,
                f.author,
                f.body.replace('\n', "\n  ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The pull request conflicts with its base: feedback that asks for a rebase.
/// Its id names the head commit, so a branch that conflicts again after a
/// rebase is new feedback.
fn conflict(ticket: &Ticket, pr: &PullRequest) -> Option<Feedback> {
    if pr.mergeable != Some(false) {
        return None;
    }
    let base = ticket
        .base_ref()
        .unwrap_or_else(|| "the base branch".into());
    Some(Feedback {
        id: format!("conflict-{}", pr.head_sha),
        kind: FeedbackKind::Conflict,
        author: "amaru".into(),
        body: format!(
            "The pull request has merge conflicts with `{base}`. Rebase the branch onto `{base}` and resolve them."
        ),
        path: None,
        line: None,
        node_id: None,
        on_pr: None,
    })
}

async fn pending(
    svc: &Services,
    project: &ProjectSettings,
    ticket: &Ticket,
    pr: &PullRequest,
) -> Result<Vec<Feedback>> {
    let mut all = svc.forge.feedback(&ticket.repo, pr).await?;
    all.extend(conflict(ticket, pr));
    all.extend(carried_over(svc, ticket, pr).await?);
    let bot = svc.settings.daemon.bot_login.as_deref();
    Ok(actionable(project, bot, ticket, all))
}

/// The review a takeover's original pull request still waits on: what
/// people asked of it is asked of the new one. Only while the original is
/// open, and only reviews and comments: its checks and conflicts were about
/// a branch the takeover replaced. Costs five GitHub calls per poll (the
/// pull request, its reviews, line comments, comments and checks) until the
/// original closes.
async fn carried_over(svc: &Services, ticket: &Ticket, pr: &PullRequest) -> Result<Vec<Feedback>> {
    let Some(original) = ticket.supersedes.filter(|n| *n != pr.number) else {
        return Ok(Vec::new());
    };
    let old = svc.forge.pr(&ticket.repo, original).await?;
    if !old.open {
        return Ok(Vec::new());
    }
    let feedback = svc.forge.feedback(&ticket.repo, &old).await?;
    Ok(feedback
        .into_iter()
        .filter(|f| !matches!(f.kind, FeedbackKind::FailedCheck | FeedbackKind::Conflict))
        .map(|f| Feedback {
            on_pr: Some(original),
            ..f
        })
        .collect())
}

/// React to feedback the agent will act on, so the reviewer sees it is being
/// addressed. Best-effort: a token that may not react must not stop the
/// ticket. Each review or comment gets one attempt, whatever the outcome.
async fn acknowledge(
    svc: &Services,
    project: &ProjectSettings,
    ticket: &mut Ticket,
    feedback: &[Feedback],
) {
    let reaction = project.review.reaction;
    if reaction.github_name().is_none() {
        return;
    }
    for item in feedback {
        let automatic = matches!(
            item.kind,
            FeedbackKind::FailedCheck | FeedbackKind::Conflict
        );
        if automatic || ticket.reacted_feedback.contains(&item.id) {
            continue;
        }
        ticket.reacted_feedback.push(item.id.clone());
        if let Err(e) = svc.forge.react(item, reaction).await {
            let error = format!("{e:#}");
            crate::scheduler::log(&format!(
                "{}: cannot react to {}: {error}",
                ticket.reference(),
                item.id
            ));
            let payload = json!({ "feedback": item.id, "error": error });
            // Losing this event only loses the note; the ticket goes on.
            crate::scheduler::log_err(
                svc.store.event(ticket.id, "REACTION_SKIPPED", &payload),
                &format!("{}: cannot record REACTION_SKIPPED", ticket.reference()),
            );
        }
    }
}

/// Mark a ticket whose pull request merged as done, and let it go.
/// If undelivered guidance exists, log it: the PR has merged, so
/// the guidance cannot be delivered to the merged branch.
pub async fn finish(svc: &Services, ticket: &mut Ticket) -> Result<()> {
    let pending = svc.store.pending_guidance(ticket.id)?;
    if !pending.is_empty() {
        let ids: Vec<i64> = pending.iter().map(|g| g.id).collect();
        svc.store.event(
            ticket.id,
            "GUIDANCE_EXPIRED",
            &json!({ "ids": ids, "reason": "pull request merged" }),
        )?;
    }
    ticket.state = State::Done;
    svc.store
        .save_with_event(ticket, None, "STATE", &json!({ "to": State::Done }))?;
    // Tickets stacked on this one retarget themselves, each from its own job
    // (see `poll_review` and `Job::retarget_if_parent_merged`): a parent job
    // must never write to a dependent that may be running. Waking the
    // scheduler only lets them notice the merge sooner.
    wake_dependents(svc, ticket)?;
    release(svc, ticket).await
}

/// Wake the scheduler when tickets are stacked on this one, so they re-poll
/// and rebase or retarget onto its new tip or base without waiting for the
/// next scheduled pass.
fn wake_dependents(svc: &Services, ticket: &Ticket) -> Result<()> {
    if !svc
        .store
        .dependents(&ticket.repo, ticket.number)?
        .is_empty()
    {
        svc.wake.notify_one();
    }
    Ok(())
}

/// Let go of a ticket whose work is over: the issue loses the working label
/// and the worktree is deleted.
pub(super) async fn release(svc: &Services, ticket: &mut Ticket) -> Result<()> {
    // The ticket's end is saved already; the worktree goes either way.
    super::try_unlabel(svc, ticket, WORKING_LABEL).await;
    if let Some(worktree) = ticket.worktree.take() {
        // The ticket is let go either way: the sweep deletes a worktree
        // no unfinished ticket uses.
        crate::scheduler::log_err(
            svc.workspace.remove(&ticket.repo, &worktree).await,
            &format!("{}: cannot remove the worktree", ticket.reference()),
        );
        svc.store.save(ticket)?;
    }
    Ok(())
}

/// Whether new feedback appeared since the last addressing attempt.
fn has_new_feedback(ticket: &Ticket, feedback: &[Feedback]) -> bool {
    if ticket.addressing_feedback.is_empty() {
        return true;
    }
    feedback
        .iter()
        .any(|f| !ticket.addressing_feedback.contains(&f.id))
}

/// Check a ticket waiting for review: merged, closed, or new feedback.
pub async fn poll_review(svc: &Services, mut ticket: Ticket) -> Result<Ticket> {
    let project = svc
        .settings
        .project(&ticket.repo)
        .context("unknown project")?;
    let number = ticket.pr_number.context("ticket has no pull request")?;
    let pr = svc.forge.pr(&ticket.repo, number).await?;
    if pr.merged {
        finish(svc, &mut ticket).await?;
    } else if !pr.open {
        cancel_closed(svc, &mut ticket).await?;
    } else if ticket.stacked_on.is_some() && stacked_base_moved(svc, project, &ticket).await? {
        republish_stacked(svc, &mut ticket)?;
    } else {
        return handle_feedback(svc, project, ticket, &pr).await;
    }
    Ok(ticket)
}

/// Cancel a ticket whose pull request was closed without merging.
async fn cancel_closed(svc: &Services, ticket: &mut Ticket) -> Result<()> {
    ticket.reason = Some("the pull request was closed without merging".into());
    ticket.state = State::Cancelled;
    svc.store.save_with_event(
        ticket,
        None,
        "STATE",
        &json!({ "from": State::AwaitingReview, "to": State::Cancelled, "why": "pull request closed" }),
    )?;
    release(svc, ticket).await
}

/// The base this branch is stacked on merged or advanced: publish again so
/// `freshen` rebases (and retargets, when the parent merged) and pushes with a
/// lease. Driving it through the real publish path keeps idle stacked pull
/// requests up to date without a reviewer.
fn republish_stacked(svc: &Services, ticket: &mut Ticket) -> Result<()> {
    ticket.state = State::Publishing;
    let to = json!({ "from": State::AwaitingReview, "to": State::Publishing });
    svc.store.save_with_event(ticket, None, "STATE", &to)
}

/// Start a review round when new, actionable feedback is waiting; otherwise
/// leave the ticket awaiting review.
async fn handle_feedback(
    svc: &Services,
    project: &ProjectSettings,
    mut ticket: Ticket,
    pr: &PullRequest,
) -> Result<Ticket> {
    let feedback = pending(svc, project, &ticket, pr).await?;
    if feedback.is_empty() || !has_new_feedback(&ticket, &feedback) {
        return Ok(ticket);
    }
    acknowledge(svc, project, &mut ticket, &feedback).await;
    ticket.addressing_feedback = feedback.iter().map(|f| f.id.clone()).collect();
    start_addressing(svc, &mut ticket)?;
    Ok(ticket)
}

/// Whether a stacked ticket's base moved since its branch last sat on it: the
/// ticket it is stacked on merged, or that ticket's branch advanced past what
/// this branch contains. Either way the branch needs rebasing. A branch
/// advance is read from `origin`, with the worktree (recreated on demand) as
/// the point of comparison; without one, only a merge is detected.
///
/// Only for the built-in pipeline: a workflow-driven ticket's state belongs to
/// its run, so forcing it to `PUBLISHING` here would fight the graph driver.
async fn stacked_base_moved(
    svc: &Services,
    project: &ProjectSettings,
    ticket: &Ticket,
) -> Result<bool> {
    let Some(parent) = ticket.stacked_on else {
        return Ok(false);
    };
    if svc.store.active_run(ticket.id)?.is_some() {
        return Ok(false);
    }
    if svc
        .store
        .was_done(&ticket.repo, &Kind::issues_of(project), parent)?
    {
        return Ok(true);
    }
    let (Some(worktree), Some(parent_branch)) = (ticket.worktree.clone(), ticket.base.clone())
    else {
        return Ok(false);
    };
    if !worktree.exists() {
        return Ok(false);
    }
    let target = Target {
        upstream: project.repo.clone(),
        fork: ticket.push_to.clone().or_else(|| project.fork.clone()),
    };
    let mirror = svc.workspace.mirror(&target.upstream);
    let tip = svc.workspace.fetch_ref(&mirror, &parent_branch).await?;
    Ok(!svc.workspace.contains(&worktree, &tip).await?)
}

fn start_addressing(svc: &Services, ticket: &mut Ticket) -> Result<()> {
    ticket.state = State::AddressingReview;
    let to = json!({ "to": State::AddressingReview });
    svc.store.save_with_event(ticket, None, "STATE", &to)
}

impl Job<'_> {
    /// Resume the session with the new feedback. The change then goes
    /// through the checks and is published like any other: the round is
    /// kept on the ticket until the branch is pushed and the feedback
    /// answered, so an interruption on the way (guidance, skipped checks, a
    /// restart) does not lose it.
    pub(super) async fn address_review(&mut self) -> Result<StepEnd> {
        let number = self
            .ticket
            .pr_number
            .context("ticket has no pull request")?;
        let pr = self.svc.forge.pr(&self.ticket.repo, number).await?;
        let feedback = Box::pin(self.screened_feedback(&pr)).await?;
        if feedback.is_empty() {
            self.ticket.review = None;
            return Ok(StepEnd::NoFeedback);
        }
        let prompt = self.start_round(&pr, feedback).await?;
        let report = self.turn(&self.agent()?, &prompt, Session::Ticket).await?;
        let (report, challenges) = self.settle(report).await?;
        if let Some(round) = self.ticket.review.as_mut() {
            round.replies.clone_from(&report.replies);
            round.assumptions.clone_from(&report.assumptions);
        }
        self.conclude(report, challenges).await?;
        Box::pin(self.repair_history()).await?;
        self.commit_leftovers("Address review feedback").await?;
        self.ticket.fix_rounds = 0;
        Ok(StepEnd::Changed)
    }

    /// Fetch the base and write the agent's context, then count the round
    /// and keep it on the ticket; the prompt for the agent's turn. The
    /// context comes first: when it stops the ticket, the feedback has no
    /// reaction yet and the round is not counted, so a retry starts it
    /// afresh.
    async fn start_round(&mut self, pr: &PullRequest, feedback: Vec<Feedback>) -> Result<String> {
        self.refresh().await?;
        Box::pin(self.prepare_input(Some(pr))).await?;
        self.write_review_context(&feedback).await?;
        self.acknowledge(&feedback).await?;
        self.next_review_round()?;
        let prompt = self.review_prompt(pr, &feedback)?;
        self.ticket.review = Some(Box::new(ReviewRound {
            feedback,
            replies: Vec::new(),
            assumptions: Vec::new(),
        }));
        self.save()?;
        Ok(prompt)
    }

    /// Write the review feedback and the branch's diff for the agent, after
    /// `prepare_input` wrote the rest of its context.
    pub(super) async fn write_review_context(&mut self, feedback: &[Feedback]) -> Result<()> {
        let worktree = self.worktree()?;
        let dir = super::context::ensure_dir(&worktree)?;
        let has_reviews = feedback
            .iter()
            .any(|f| !matches!(f.kind, FeedbackKind::FailedCheck));
        if has_reviews {
            super::context::write_pr_reviews(&dir, feedback)?;
            self.context_files.push("pr-reviews.md".into());
        }
        let Some(base) = self.ticket.base_ref() else {
            self.log("the ticket has no base branch: the agent's context has no diff");
            return Ok(());
        };
        let limit = super::context::MAX_DIFF_BYTES;
        match self.svc.workspace.diff(&worktree, &base, limit).await {
            Ok((diff, total)) if !diff.trim().is_empty() => {
                super::context::write_pr_diff(&dir, &diff, total)?;
                self.context_files.push("pr-diff.md".into());
            }
            Ok(_) => {}
            Err(e) => self.skip_context("the diff of the branch", &e)?,
        }
        Ok(())
    }

    fn review_prompt(&self, pr: &PullRequest, feedback: &[Feedback]) -> Result<String> {
        let base = self.base_ref()?;
        let branch = self.ticket.branch.clone().unwrap_or_default();
        Ok(self.svc.prompts.render(
            "address_review",
            &[
                ("pr_url", &pr.url),
                ("feedback", &describe(feedback)),
                ("base", &base),
                ("branch", &branch),
            ],
        ))
    }

    /// Fetch the latest base, so that the agent can rebase onto it, and
    /// remember the commit the branch is at on `origin` before the agent
    /// turn: the lease a rewritten branch is pushed with.
    pub(super) async fn refresh(&mut self) -> Result<()> {
        self.ensure_remotes().await?;
        self.svc.workspace.sync(&self.target()).await?;
        if self.ticket.lease.is_none() {
            let branch = self.remote_branch()?;
            self.ticket.lease = self
                .svc
                .workspace
                .pushed(&self.worktree()?, &branch)
                .await?;
            self.save()?;
        }
        Ok(())
    }

    /// The new feedback that the guard lets through.
    async fn screened_feedback(&mut self, pr: &PullRequest) -> Result<Vec<Feedback>> {
        let feedback = pending(self.svc, self.project, &self.ticket, pr).await?;
        self.screen_feedback(pr.number, feedback).await
    }

    /// React to feedback that arrived after the poll, and remember it.
    async fn acknowledge(&mut self, feedback: &[Feedback]) -> Result<()> {
        acknowledge(self.svc, self.project, &mut self.ticket, feedback).await;
        self.save()
    }

    fn next_review_round(&mut self) -> Result<()> {
        self.ticket.review_rounds += 1;
        let max = self.project.review.max_rounds;
        if self.ticket.review_rounds > max {
            return Err(blocked(format!(
                "review feedback is still open after {max} rounds"
            )));
        }
        Ok(())
    }

    /// Push the branch. A branch the agent rewrote, as by a rebase onto the
    /// base, replaces the one on `origin` only while that is still at the
    /// lease, where it was before the agent changed it.
    ///
    /// For babysit mode on the first push, there is no lease: the daemon
    /// falls back to the remote tip. Work the contributor pushed between
    /// the adopt and the first publish may be overwritten.
    pub(super) async fn push_branch(&mut self, target: &Target, branch: &str) -> Result<()> {
        let worktree = self.worktree()?;
        let workspace = &self.svc.workspace;
        match workspace.pushed(&worktree, branch).await? {
            Some(tip) if !workspace.contains(&worktree, &tip).await? => {
                // A ticket from before leases were kept: what origin has now.
                let expected = self.ticket.lease.clone().unwrap_or(tip);
                self.log("pushing the rebased branch");
                if let Err(e) = workspace
                    .force_push(&worktree, target, branch, &expected)
                    .await
                {
                    // Clear the stale lease so the next retry re-reads the
                    // remote via ls-remote instead of reusing the same value.
                    self.ticket.lease = None;
                    self.save()?;
                    return Err(e);
                }
            }
            _ => workspace.push(&worktree, target, branch).await?,
        }
        self.ticket.lease = None;
        self.save()
    }

    /// Answer the review round that was just pushed, and mark its feedback
    /// handled. The round is cleared first: a failure to answer must not
    /// make the agent address the same feedback again.
    pub(super) async fn answer_review(&mut self, pr: u64) -> Result<()> {
        let Some(round) = self.ticket.review.take() else {
            return Ok(());
        };
        self.ticket
            .handled_feedback
            .extend(round.feedback.iter().map(|f| f.id.clone()));
        self.ticket.addressing_feedback.clear();
        self.save()?;
        let repo = &self.ticket.repo;
        for item in &round.feedback {
            if let Some(reply) = round.replies.iter().find(|r| r.thread_id == item.id) {
                let on = item.on_pr.unwrap_or(pr);
                self.svc.forge.reply(repo, on, item, &reply.body).await?;
            }
        }
        let summary = self.ticket.summary.clone().unwrap_or_default();
        let skipped = if self.ticket.checks_skipped_by.is_some() {
            "\n\nThe person who runs Amaru skipped the project checks for this change."
        } else {
            ""
        };
        let decisions = super::steps::decisions(&round.assumptions);
        let note = format!("Amaru addressed the latest feedback:\n\n{summary}{decisions}{skipped}");
        self.svc.source.comment(repo, pr, &note).await
    }
}
