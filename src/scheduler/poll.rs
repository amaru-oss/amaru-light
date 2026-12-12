//! Polling open PRs and issues into the in-memory cache.

use super::{Scheduler, log};
use crate::{
    forge::{CheckRun, OpenPr, PrReview},
    scheduler::cache::{IssueState, PrState},
    signal,
};
use anyhow::Result;

impl Scheduler {
    /// Fetch open PRs for every configured project and update the cache.
    pub(super) async fn poll_prs(&self) -> Result<()> {
        let svc = self.svc();
        let projects = svc.settings.projects.clone();
        for project in &projects {
            if let Err(e) = self.poll_prs_for(&project.repo).await {
                log(&format!("{}: cannot list PRs: {e:#}", project.repo));
            }
        }
        Ok(())
    }

    /// Fetch open issues for every configured project and update the cache.
    /// This runs independently of `claim_new`, so projects in Manual intake
    /// or with `can_work` false still get their issues cached.
    pub(super) async fn poll_issues(&self) -> Result<()> {
        let svc = self.svc();
        let projects = svc.settings.projects.clone();
        for project in &projects {
            if let Err(e) = self.poll_issues_for(&project.repo).await {
                log(&format!("{}: cannot list issues: {e:#}", project.repo));
            }
        }
        Ok(())
    }

    async fn poll_prs_for(&self, repo: &str) -> Result<()> {
        let svc = self.svc();
        let open = svc.forge.open_prs(repo).await?;
        let Some(open) = open else {
            return Ok(());
        };
        let old = self.cache.prs(repo);
        let mut states = Vec::with_capacity(open.len());
        for pr in &open {
            let details = self.pr_details(repo, pr).await;
            states.push(details);
        }
        let mut events = signal::detect_pr_signals(repo, &old, &states);
        self.detect_disappeared(repo, &old, &states, &mut events)
            .await;
        self.cache.set_prs(repo, states);
        self.emit(events);
        Ok(())
    }

    async fn poll_issues_for(&self, repo: &str) -> Result<()> {
        let svc = self.svc();
        let open = svc.forge.open_issues(repo).await?;
        let Some(issues) = open else {
            return Ok(());
        };
        self.cache_issues(repo, &issues);
        Ok(())
    }

    async fn detect_disappeared(
        &self,
        repo: &str,
        old: &[PrState],
        new: &[PrState],
        events: &mut Vec<signal::SignalEvent>,
    ) {
        let svc = self.svc();
        for number in signal::disappeared_pr_numbers(old, new) {
            let Some(old_pr) = old.iter().find(|p| p.number == number) else {
                continue;
            };
            match svc.forge.pr(repo, number).await {
                Ok(pr) => {
                    events.push(signal::closed_or_merged(repo, old_pr, pr.merged));
                }
                Err(e) => {
                    log(&format!(
                        "{repo}#{number}: cannot determine merge state: {e:#}"
                    ));
                }
            }
        }
    }

    fn emit(&self, events: Vec<signal::SignalEvent>) {
        for event in events {
            let _ = self.signal_tx.send(event);
        }
    }

    async fn pr_details(&self, repo: &str, pr: &OpenPr) -> PrState {
        let prev = self.cached_pr(repo, pr.number);
        let fields = self.refresh_pr_fields(repo, pr, prev.as_ref()).await;
        build_pr_state(pr, fields)
    }

    async fn refresh_pr_fields(
        &self,
        repo: &str,
        pr: &OpenPr,
        prev: Option<&PrState>,
    ) -> RefreshedFields {
        let head_changed = prev.is_none_or(|p| p.head_sha != pr.head_sha);
        let needs_ci = head_changed || prev.is_none_or(|p| p.ci_status == "pending");
        let needs_reviews = head_changed || pr_updated(prev, &pr.updated_at);
        RefreshedFields {
            ci: if needs_ci {
                self.fetch_ci(repo, pr).await
            } else {
                carry_ci(prev)
            },
            reviews: if needs_reviews {
                self.fetch_reviews(repo, pr).await
            } else {
                carry_reviews(prev)
            },
            detail: if head_changed {
                self.fetch_detail(repo, pr).await
            } else {
                carry_detail(prev)
            },
        }
    }

    fn cached_pr(&self, repo: &str, number: u64) -> Option<PrState> {
        self.cache
            .prs(repo)
            .into_iter()
            .find(|p| p.number == number)
    }

    async fn fetch_ci(&self, repo: &str, pr: &OpenPr) -> (String, Vec<String>) {
        let svc = self.svc();
        match svc.forge.check_runs(repo, &pr.head_sha).await {
            Ok(runs) => ci_summary(&runs),
            Err(e) => {
                log(&format!("{repo}#{}: cannot fetch CI: {e:#}", pr.number));
                ("pending".to_owned(), Vec::new())
            }
        }
    }

    async fn fetch_reviews(&self, repo: &str, pr: &OpenPr) -> (u32, String) {
        let svc = self.svc();
        match svc.forge.pr_reviews(repo, pr.number).await {
            Ok(revs) => review_summary(&revs),
            Err(e) => {
                log(&format!(
                    "{repo}#{}: cannot fetch reviews: {e:#}",
                    pr.number
                ));
                (0, "pending".to_owned())
            }
        }
    }

    async fn fetch_detail(&self, repo: &str, pr: &OpenPr) -> (Option<bool>, u64, u64) {
        let svc = self.svc();
        match svc.forge.pr_detail(repo, pr.number).await {
            Ok(d) => (d.mergeable, d.additions, d.deletions),
            Err(e) => {
                log(&format!(
                    "{repo}#{}: cannot fetch PR detail: {e:#}",
                    pr.number
                ));
                (None, 0, 0)
            }
        }
    }

    /// Build issue state from already-fetched issues and store in the cache.
    pub(super) fn cache_issues(&self, repo: &str, issues: &[crate::forge::Issue]) {
        let old = self.cache.issues(repo);
        let states: Vec<IssueState> = issues
            .iter()
            .filter(|i| i.open)
            .map(|i| IssueState {
                number: i.number,
                title: i.title.clone(),
                author: i.author.clone(),
                labels: i.labels.clone(),
                assignee: i.assignees.first().cloned(),
                milestone: i.milestone.clone(),
                created_at: i.created_at.clone(),
            })
            .collect();
        let events = signal::detect_issue_signals(repo, &old, &states);
        self.cache.set_issues(repo, states);
        self.emit(events);
    }
}

struct RefreshedFields {
    ci: (String, Vec<String>),
    reviews: (u32, String),
    detail: (Option<bool>, u64, u64),
}

fn build_pr_state(pr: &OpenPr, f: RefreshedFields) -> PrState {
    PrState {
        number: pr.number,
        title: pr.title.clone(),
        author: pr.author.clone(),
        labels: pr.labels.clone(),
        draft: pr.draft,
        head_sha: pr.head_sha.clone(),
        base_branch: pr.base_branch.clone(),
        ci_status: f.ci.0,
        failed_checks: f.ci.1,
        approvals: f.reviews.0,
        review_state: f.reviews.1,
        mergeable: f.detail.0,
        additions: f.detail.1,
        deletions: f.detail.2,
        created_at: pr.created_at.clone(),
        updated_at: pr.updated_at.clone(),
    }
}

fn pr_updated(prev: Option<&PrState>, updated_at: &str) -> bool {
    prev.is_none_or(|p| p.updated_at != updated_at)
}

fn carry_ci(prev: Option<&PrState>) -> (String, Vec<String>) {
    match prev {
        Some(p) => (p.ci_status.clone(), p.failed_checks.clone()),
        None => ("pending".into(), Vec::new()),
    }
}

fn carry_reviews(prev: Option<&PrState>) -> (u32, String) {
    match prev {
        Some(p) => (p.approvals, p.review_state.clone()),
        None => (0, "pending".into()),
    }
}

const fn carry_detail(prev: Option<&PrState>) -> (Option<bool>, u64, u64) {
    match prev {
        Some(p) => (p.mergeable, p.additions, p.deletions),
        None => (None, 0, 0),
    }
}

fn ci_summary(runs: &[CheckRun]) -> (String, Vec<String>) {
    if runs.is_empty() {
        return ("pending".to_owned(), Vec::new());
    }
    let mut failed = Vec::new();
    let mut all_passed = true;
    for run in runs {
        match run.conclusion.as_deref() {
            Some("success" | "skipped" | "neutral") => {}
            Some("failure" | "timed_out" | "cancelled" | "action_required" | "stale") => {
                all_passed = false;
                failed.push(run.name.clone());
            }
            _ => {
                all_passed = false;
            }
        }
    }
    if all_passed {
        ("green".to_owned(), Vec::new())
    } else if failed.is_empty() {
        ("pending".to_owned(), Vec::new())
    } else {
        ("red".to_owned(), failed)
    }
}

fn review_summary(reviews: &[PrReview]) -> (u32, String) {
    let mut approvals: u32 = 0;
    let mut changes_requested = false;
    let mut seen = std::collections::HashMap::new();
    for review in reviews {
        match review.state.as_str() {
            "COMMENTED" | "PENDING" => {}
            "DISMISSED" => {
                seen.remove(&review.author);
            }
            _ => {
                seen.insert(review.author.clone(), review.state.clone());
            }
        }
    }
    for state in seen.values() {
        match state.as_str() {
            "APPROVED" => approvals = approvals.saturating_add(1),
            "CHANGES_REQUESTED" => changes_requested = true,
            _ => {}
        }
    }
    let state = if changes_requested {
        "changes_requested"
    } else if approvals > 0 {
        "approved"
    } else {
        "pending"
    };
    (approvals, state.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_all_green() {
        let runs = vec![
            CheckRun {
                name: "build".into(),
                conclusion: Some("success".into()),
            },
            CheckRun {
                name: "lint".into(),
                conclusion: Some("success".into()),
            },
        ];
        let (status, failed) = ci_summary(&runs);
        assert_eq!(status, "green");
        assert!(failed.is_empty());
    }

    #[test]
    fn ci_with_failure() {
        let runs = vec![
            CheckRun {
                name: "build".into(),
                conclusion: Some("success".into()),
            },
            CheckRun {
                name: "tests".into(),
                conclusion: Some("failure".into()),
            },
        ];
        let (status, failed) = ci_summary(&runs);
        assert_eq!(status, "red");
        assert_eq!(failed, ["tests"]);
    }

    #[test]
    fn ci_cancelled_is_red() {
        let runs = vec![CheckRun {
            name: "build".into(),
            conclusion: Some("cancelled".into()),
        }];
        let (status, failed) = ci_summary(&runs);
        assert_eq!(status, "red");
        assert_eq!(failed, ["build"]);
    }

    #[test]
    fn ci_action_required_is_red() {
        let runs = vec![CheckRun {
            name: "deploy".into(),
            conclusion: Some("action_required".into()),
        }];
        let (status, failed) = ci_summary(&runs);
        assert_eq!(status, "red");
        assert_eq!(failed, ["deploy"]);
    }

    #[test]
    fn ci_pending_when_in_progress() {
        let runs = vec![CheckRun {
            name: "build".into(),
            conclusion: None,
        }];
        let (status, failed) = ci_summary(&runs);
        assert_eq!(status, "pending");
        assert!(failed.is_empty());
    }

    #[test]
    fn ci_empty_is_pending() {
        let (status, failed) = ci_summary(&[]);
        assert_eq!(status, "pending");
        assert!(failed.is_empty());
    }

    #[test]
    fn review_approved() {
        let reviews = vec![PrReview {
            state: "APPROVED".into(),
            author: "alice".into(),
        }];
        let (approvals, state) = review_summary(&reviews);
        assert_eq!(approvals, 1);
        assert_eq!(state, "approved");
    }

    #[test]
    fn review_changes_requested_wins() {
        let reviews = vec![
            PrReview {
                state: "APPROVED".into(),
                author: "alice".into(),
            },
            PrReview {
                state: "CHANGES_REQUESTED".into(),
                author: "bob".into(),
            },
        ];
        let (approvals, state) = review_summary(&reviews);
        assert_eq!(approvals, 1);
        assert_eq!(state, "changes_requested");
    }

    #[test]
    fn review_latest_per_author_wins() {
        let reviews = vec![
            PrReview {
                state: "CHANGES_REQUESTED".into(),
                author: "alice".into(),
            },
            PrReview {
                state: "APPROVED".into(),
                author: "alice".into(),
            },
        ];
        let (approvals, state) = review_summary(&reviews);
        assert_eq!(approvals, 1);
        assert_eq!(state, "approved");
    }

    #[test]
    fn review_comment_does_not_dismiss_approval() {
        let reviews = vec![
            PrReview {
                state: "APPROVED".into(),
                author: "alice".into(),
            },
            PrReview {
                state: "COMMENTED".into(),
                author: "alice".into(),
            },
        ];
        let (approvals, state) = review_summary(&reviews);
        assert_eq!(approvals, 1);
        assert_eq!(state, "approved");
    }

    #[test]
    fn review_dismissed_clears_prior_state() {
        let reviews = vec![
            PrReview {
                state: "APPROVED".into(),
                author: "alice".into(),
            },
            PrReview {
                state: "DISMISSED".into(),
                author: "alice".into(),
            },
        ];
        let (approvals, state) = review_summary(&reviews);
        assert_eq!(approvals, 0);
        assert_eq!(state, "pending");
    }

    #[test]
    fn review_pending_is_ignored() {
        let reviews = vec![PrReview {
            state: "PENDING".into(),
            author: "alice".into(),
        }];
        let (approvals, state) = review_summary(&reviews);
        assert_eq!(approvals, 0);
        assert_eq!(state, "pending");
    }

    #[test]
    fn review_no_reviews_is_pending() {
        let (approvals, state) = review_summary(&[]);
        assert_eq!(approvals, 0);
        assert_eq!(state, "pending");
    }
}
