//! Claiming new issues from the configured intake.
//!
//! The polling path (`claim_new`) fetches issues from the forge and
//! evaluates dispatch rules to decide which workflow each issue should
//! use.  The same rules are also evaluated reactively by the dispatch
//! loop when an `ISSUE_LABELED` signal fires between poll cycles.

use super::{Intake, Scheduler, has_label, log, rank};
use crate::{
    dispatch::{self, DispatchRule},
    forge::{Issue, Selector},
    lifecycle::{BLOCKED_LABEL, Services, WORKING_LABEL},
    scheduler::cache::IssueState,
    settings::ProjectSettings,
    signal::SignalContext,
    ticket::Origin,
};
use anyhow::Result;

/// Whether `dependency` has an open pull request: either through a ticket
/// in the store, or through an external PR on the forge.
async fn dependency_has_pr(svc: &Services, repo: &str, dependency: u64) -> Result<bool> {
    let parent = svc.store.open_ticket(repo, dependency)?;
    if parent.is_some_and(|p| p.pr_number.is_some()) {
        return Ok(true);
    }
    let external = svc.forge.prs_for_issue(repo, dependency).await?;
    Ok(external.iter().any(|pr| pr.open))
}

/// Whether `issue` should be skipped because of its labels, prior work, or
/// because someone else already opened a PR for it.
fn skip_by_label_or_history(
    project: &ProjectSettings,
    issue: &Issue,
    store: &crate::db::Store,
) -> Result<bool> {
    let analyzed = project
        .intake
        .analyze_label
        .as_deref()
        .is_some_and(|l| has_label(issue, l));
    let stays_open = project.jira.is_some() || project.tickets_from.is_some() || analyzed;
    if stays_open && store.was_done(&project.repo, issue.number)? {
        return Ok(true);
    }
    let skipped = project
        .intake
        .skip_labels
        .iter()
        .any(|l| has_label(issue, l));
    Ok(skipped || has_label(issue, WORKING_LABEL) || has_label(issue, BLOCKED_LABEL))
}

impl Scheduler {
    pub(super) async fn claim_new(&self) -> Result<()> {
        let svc = self.svc();
        let projects = svc.settings.projects.clone();
        for project in &projects {
            if !self.can_work(project) {
                continue;
            }
            let found = match &self.intake {
                Intake::Autonomous => self.autonomous(project).await,
                Intake::Milestone { repo, milestone }
                    if repo.eq_ignore_ascii_case(&project.repo) =>
                {
                    self.svc().source.milestone(repo, milestone).await
                }
                Intake::Milestone { .. } | Intake::Manual => continue,
            };
            match found {
                Ok(issues) => {
                    self.cache_issues(&project.repo, &issues);
                    self.claim_ready(project, issues).await?;
                }
                Err(e) => log(&format!("{}: cannot list issues: {e:#}", project.repo)),
            }
        }
        Ok(())
    }

    async fn autonomous(&self, project: &ProjectSettings) -> Result<Vec<Issue>> {
        let mut labels = project.intake.labels.clone();
        labels.extend(project.intake.analyze_label.clone());
        let selector = Selector {
            labels,
            assignee: project.intake.assignee.clone(),
        };
        self.svc().source.eligible(&project.repo, &selector).await
    }

    /// Claim issues that can start now, best ranked first.  Each issue
    /// is matched against the project's dispatch rules (explicit rules
    /// first, then rules generated from the intake config) to decide
    /// which workflow drives it.
    async fn claim_ready(&self, project: &ProjectSettings, mut issues: Vec<Issue>) -> Result<()> {
        issues.sort_by_key(|i| rank(i, &project.intake.priority_labels));
        let rules = dispatch::effective_rules(project);
        let origin = match self.intake {
            Intake::Milestone { .. } => Origin::Milestone,
            _ => Origin::Autonomous,
        };
        let svc = self.svc();
        for issue in issues {
            if !self.can_start(project, &issue)? {
                continue;
            }
            // Additional async checks: skip if an external PR already
            // references this issue, and verify dependencies via forge.
            let existing = svc
                .forge
                .prs_for_issue(&project.repo, issue.number)
                .await?;
            if existing.iter().any(|pr| pr.open) {
                continue;
            }
            let mut deps_ok = true;
            for dependency in &issue.blocked_by {
                if !dependency_has_pr(&svc, &project.repo, *dependency).await? {
                    deps_ok = false;
                    break;
                }
            }
            if !deps_ok {
                continue;
            }
            let workflow = match match_issue_rule(&rules, &issue) {
                Some(w) if w == "ignore" => continue,
                Some(w) => w,
                None if matches!(self.intake, Intake::Milestone { .. }) => "implement".into(),
                None => continue,
            };
            if let Some(mut ticket) = self
                .svc()
                .store
                .claim_issue(&project.repo, &issue, origin)?
            {
                ticket.reason = Some(format!("dispatch:{workflow}"));
                self.svc().store.save(&ticket)?;
                log(&format!("claimed {} -> {workflow}", ticket.reference()));
            }
        }
        Ok(())
    }

    /// Not skipped, not taken, not already done (for issues that stay
    /// open), not working or blocked.  Used by both the polling path
    /// and the signal dispatch path.
    pub(super) fn can_start(&self, project: &ProjectSettings, issue: &Issue) -> Result<bool> {
        let store = &self.svc().store;
        if !issue.open || store.open_ticket(&project.repo, issue.number)?.is_some() {
            return Ok(false);
        }
        if skip_by_label_or_history(project, issue, store)? {
            return Ok(false);
        }
        for dependency in &issue.blocked_by {
            let parent = store.open_ticket(&project.repo, *dependency)?;
            if parent.and_then(|p| p.pr_number).is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Evaluate `ISSUE_LABELED` rules against an issue's labels.  Returns
/// the workflow of the first rule that matches, or `None`.
fn match_issue_rule(rules: &[DispatchRule], issue: &Issue) -> Option<String> {
    let ctx = SignalContext::Issue(IssueState {
        number: issue.number,
        title: issue.title.clone(),
        labels: issue.labels.clone(),
        assignee: issue.assignees.first().cloned(),
        milestone: issue.milestone.clone(),
        created_at: issue.created_at.clone(),
        ..IssueState::default()
    });
    let issue_rules: Vec<&DispatchRule> = rules
        .iter()
        .filter(|r| r.enabled && r.signal == "ISSUE_LABELED")
        .collect();
    for rule in issue_rules {
        if rule.condition_holds(&ctx) {
            return Some(rule.workflow.clone());
        }
    }
    None
}
