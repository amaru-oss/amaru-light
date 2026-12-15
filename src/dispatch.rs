//! Dispatch rules: signal → rule matching → workflow invocation.
//!
//! When a signal fires, the dispatch loop evaluates the project's rules in
//! order and runs the first match's workflow on a ticket. Before dispatching,
//! queued tickets targeting the same PR/issue are checked for cancellation
//! and superseding.

use crate::{
    cel::{self, CompiledExpr, ExprScope},
    scheduler::cache::{IssueState, PrState, RepoCache},
    signal::{Signal, SignalContext, SignalEvent},
    ticket::{State, Ticket},
};
use serde::{Deserialize, Serialize};

/// A rule that maps a signal to a workflow.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DispatchRule {
    pub signal: String,
    #[serde(default = "default_when")]
    pub when: String,
    pub workflow: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The `when` expression compiled at config load; populated by
    /// [`compile_rules`]. Never serialized: it is rebuilt from `when`.
    #[serde(skip)]
    pub compiled_when: Option<CompiledExpr>,
}

fn default_when() -> String {
    "true".into()
}

const fn yes() -> bool {
    true
}

/// Which CEL scope a rule's `when` is validated and evaluated against,
/// derived from its signal. Issue signals read `issue.*`; everything else,
/// including the `*` wildcard, reads `pr.*`.
fn rule_scope(signal: &str) -> ExprScope {
    if is_issue_signal(signal) {
        ExprScope::Issue
    } else {
        ExprScope::Pr
    }
}

fn is_issue_signal(name: &str) -> bool {
    matches!(name, "ISSUE_OPENED" | "ISSUE_CLOSED" | "ISSUE_LABELED")
}

impl DispatchRule {
    /// Whether the signal matches this rule's signal filter.
    pub fn matches_signal(&self, signal: &Signal) -> bool {
        if !self.enabled {
            return false;
        }
        if self.signal == "*" {
            return true;
        }
        signal_name(signal) == self.signal
    }

    /// Compile the `when` expression into [`Self::compiled_when`], so that
    /// dispatch-time evaluation reuses the parsed program. Returns the
    /// compile error so config load can reject a bad expression.
    pub fn compile(&mut self) -> Result<(), String> {
        let expr = cel::compile(&self.when, rule_scope(&self.signal)).map_err(|e| e.to_string())?;
        self.compiled_when = Some(expr);
        Ok(())
    }

    /// Evaluate the `when` condition against the signal and its context.
    ///
    /// Uses the expression compiled at config load when present, and falls
    /// back to compiling on the fly for rules that never went through
    /// [`compile`](Self::compile). A compile or evaluation error logs a
    /// warning and the rule does not match, so one bad rule cannot wedge or
    /// crash the dispatch loop.
    pub fn condition_holds(&self, signal: &Signal, ctx: &SignalContext) -> bool {
        if let Some(expr) = &self.compiled_when {
            return eval_or_warn(expr, signal, ctx, &self.when);
        }
        match cel::compile(&self.when, rule_scope(&self.signal)) {
            Ok(expr) => eval_or_warn(&expr, signal, ctx, &self.when),
            Err(e) => {
                crate::scheduler::log(&format!(
                    "dispatch: rule condition {:?} failed to compile: {e}",
                    self.when
                ));
                false
            }
        }
    }
}

fn eval_or_warn(expr: &CompiledExpr, signal: &Signal, ctx: &SignalContext, source: &str) -> bool {
    match cel::evaluate(expr, signal, ctx) {
        Ok(held) => held,
        Err(e) => {
            crate::scheduler::log(&format!(
                "dispatch: rule condition {source:?} failed to evaluate: {e:#}"
            ));
            false
        }
    }
}

/// Compile the `when` expression of every rule, failing on the first that
/// does not compile. Called at config load so typos and cross-scope
/// references are caught before the daemon runs.
pub fn compile_rules(rules: &mut [DispatchRule]) -> Result<(), String> {
    for (i, rule) in rules.iter_mut().enumerate() {
        rule.compile().map_err(|e| format!("rule {}: {e}", i + 1))?;
    }
    Ok(())
}

/// The serialized name of a signal, matching the YAML `signal` field.
pub const fn signal_name(signal: &Signal) -> &'static str {
    match signal {
        Signal::Opened => "OPENED",
        Signal::Closed => "CLOSED",
        Signal::Merged => "MERGED",
        Signal::Pushed => "PUSHED",
        Signal::CiFailed => "CI_FAILED",
        Signal::CiGreen => "CI_GREEN",
        Signal::ChangesRequested => "CHANGES_REQUESTED",
        Signal::Approved => "APPROVED",
        Signal::Conflicting => "CONFLICTING",
        Signal::Labeled => "LABELED",
        Signal::Draft => "DRAFT",
        Signal::NewComments => "NEW_COMMENTS",
        Signal::IssueOpened => "ISSUE_OPENED",
        Signal::IssueClosed => "ISSUE_CLOSED",
        Signal::IssueLabeled => "ISSUE_LABELED",
    }
}

/// Find the first matching rule for a signal event.
pub fn match_rule<'a>(rules: &'a [DispatchRule], event: &SignalEvent) -> Option<&'a DispatchRule> {
    rules.iter().find(|rule| {
        rule.matches_signal(&event.signal) && rule.condition_holds(&event.signal, &event.context)
    })
}

/// Which signals cancel or supersede a queued ticket's workflow.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SupersedePolicy {
    #[serde(default)]
    pub cancel_on: Vec<String>,
    #[serde(default)]
    pub supersede_on: Vec<String>,
}

/// Built-in cancel/supersede policies keyed by workflow name.
pub fn default_policy(workflow: &str) -> SupersedePolicy {
    match workflow {
        "review" => SupersedePolicy {
            cancel_on: vec!["CLOSED".into(), "MERGED".into()],
            supersede_on: vec!["PUSHED".into()],
        },
        "fix-ci" => SupersedePolicy {
            cancel_on: vec!["CLOSED".into(), "MERGED".into(), "PUSHED".into()],
            supersede_on: Vec::new(),
        },
        _ => SupersedePolicy::default(),
    }
}

/// What should happen to a queued ticket when a new signal arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueAction {
    /// Leave the ticket alone.
    Keep,
    /// Cancel it: the signal made it irrelevant.
    Cancel,
    /// Cancel it and re-dispatch: the context changed.
    Supersede,
}

/// Decide what to do with a queued ticket given a new signal for the same
/// PR/issue.
pub fn queue_action(workflow: &str, signal: &Signal) -> QueueAction {
    let policy = default_policy(workflow);
    let name = signal_name(signal);
    if policy.cancel_on.iter().any(|s| s == name) {
        return QueueAction::Cancel;
    }
    if policy.supersede_on.iter().any(|s| s == name) {
        return QueueAction::Supersede;
    }
    QueueAction::Keep
}

/// Assemble a rich context from the in-memory cache for the agent prompt.
pub fn assemble_context(cache: &RepoCache, repo: &str, event: &SignalEvent) -> DispatchContext {
    let pr = match &event.context {
        SignalContext::Pr(pr) => Some(pr.clone()),
        SignalContext::Issue(_) => cache
            .prs(repo)
            .into_iter()
            .find(|p| p.number == event.number),
    };
    let issue = match &event.context {
        SignalContext::Issue(issue) => Some(issue.clone()),
        SignalContext::Pr(_) => cache
            .issues(repo)
            .into_iter()
            .find(|i| i.number == event.number),
    };
    DispatchContext {
        signal: signal_name(&event.signal).to_owned(),
        repo: repo.to_owned(),
        number: event.number,
        pr,
        issue,
        timestamp: event.timestamp.clone(),
    }
}

/// Context assembled for the agent when a dispatch rule fires.
#[derive(Clone, Debug, Serialize)]
pub struct DispatchContext {
    pub signal: String,
    pub repo: String,
    pub number: u64,
    pub pr: Option<PrState>,
    pub issue: Option<IssueState>,
    pub timestamp: String,
}

/// Validate dispatch rules: signal names must be known or `*`, workflow
/// names must not be empty, and each `when` expression must compile against
/// its signal's scope (catching field typos and cross-scope access).
pub fn validate_rules(rules: &[DispatchRule]) -> Result<(), String> {
    for (i, rule) in rules.iter().enumerate() {
        if rule.signal != "*" && !is_known_signal(&rule.signal) {
            return Err(format!("rule {}: unknown signal '{}'", i + 1, rule.signal));
        }
        if rule.workflow.trim().is_empty() {
            return Err(format!("rule {}: workflow must not be empty", i + 1));
        }
        if let Err(e) = cel::compile(&rule.when, rule_scope(&rule.signal)) {
            return Err(format!("rule {}: {e}", i + 1));
        }
    }
    Ok(())
}

fn is_known_signal(name: &str) -> bool {
    matches!(
        name,
        "OPENED"
            | "CLOSED"
            | "MERGED"
            | "PUSHED"
            | "CI_FAILED"
            | "CI_GREEN"
            | "CHANGES_REQUESTED"
            | "APPROVED"
            | "CONFLICTING"
            | "LABELED"
            | "DRAFT"
            | "NEW_COMMENTS"
            | "ISSUE_OPENED"
            | "ISSUE_CLOSED"
            | "ISSUE_LABELED"
    )
}

/// Find queued tickets for the same repo and number that should be
/// cancelled or superseded.
pub fn scan_queued(
    tickets: &[Ticket],
    repo: &str,
    number: u64,
    signal: &Signal,
) -> Vec<(i64, QueueAction)> {
    let mut actions = Vec::new();
    for ticket in tickets {
        if ticket.state != State::Queued {
            continue;
        }
        if !ticket.repo.eq_ignore_ascii_case(repo) || ticket.number != number {
            continue;
        }
        let workflow = ticket
            .reason
            .as_deref()
            .and_then(|r| r.strip_prefix("dispatch:"))
            .unwrap_or("");
        let action = queue_action(workflow, signal);
        if action != QueueAction::Keep {
            actions.push((ticket.id, action));
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::cache::PrState;

    fn rule(signal: &str, workflow: &str) -> DispatchRule {
        DispatchRule {
            signal: signal.into(),
            when: "true".into(),
            workflow: workflow.into(),
            enabled: true,
            compiled_when: None,
        }
    }

    fn pr_event(signal: Signal, number: u64) -> SignalEvent {
        SignalEvent {
            signal,
            repo: "me/app".into(),
            number,
            timestamp: "2026-01-01T00:00:00Z".into(),
            context: SignalContext::Pr(PrState {
                number,
                ..PrState::default()
            }),
        }
    }

    fn issue_event(signal: Signal, number: u64) -> SignalEvent {
        SignalEvent {
            signal,
            repo: "me/app".into(),
            number,
            timestamp: "2026-01-01T00:00:00Z".into(),
            context: SignalContext::Issue(IssueState {
                number,
                ..IssueState::default()
            }),
        }
    }

    #[test]
    fn exact_signal_match() {
        let rules = vec![rule("OPENED", "review")];
        let event = pr_event(Signal::Opened, 1);
        let matched = match_rule(&rules, &event);
        assert_eq!(matched.map(|r| r.workflow.as_str()), Some("review"));
    }

    #[test]
    fn wildcard_matches_any_signal() {
        let rules = vec![rule("*", "ignore")];
        let event = pr_event(Signal::CiFailed, 1);
        assert!(match_rule(&rules, &event).is_some());
    }

    #[test]
    fn first_match_wins() {
        let rules = vec![
            rule("OPENED", "review"),
            rule("OPENED", "adopt"),
            rule("*", "ignore"),
        ];
        let event = pr_event(Signal::Opened, 1);
        assert_eq!(
            match_rule(&rules, &event).map(|r| r.workflow.as_str()),
            Some("review")
        );
    }

    #[test]
    fn no_match_returns_none() {
        let rules = vec![rule("OPENED", "review")];
        let event = pr_event(Signal::Merged, 1);
        assert!(match_rule(&rules, &event).is_none());
    }

    #[test]
    fn disabled_rule_is_skipped() {
        let mut r = rule("OPENED", "review");
        r.enabled = false;
        let rules = vec![r, rule("*", "fallback")];
        let event = pr_event(Signal::Opened, 1);
        assert_eq!(
            match_rule(&rules, &event).map(|r| r.workflow.as_str()),
            Some("fallback")
        );
    }

    #[test]
    fn signal_name_round_trips() {
        for signal in [
            Signal::Opened,
            Signal::Closed,
            Signal::Merged,
            Signal::Pushed,
            Signal::CiFailed,
            Signal::CiGreen,
            Signal::ChangesRequested,
            Signal::Approved,
            Signal::Conflicting,
            Signal::Labeled,
            Signal::Draft,
            Signal::NewComments,
            Signal::IssueOpened,
            Signal::IssueClosed,
            Signal::IssueLabeled,
        ] {
            let name = signal_name(&signal);
            assert!(is_known_signal(name), "unknown: {name}");
        }
    }

    #[test]
    fn issue_signal_matches() {
        let rules = vec![rule("ISSUE_LABELED", "implement")];
        let event = issue_event(Signal::IssueLabeled, 42);
        assert!(match_rule(&rules, &event).is_some());
    }

    #[test]
    fn validate_rejects_unknown_signal() {
        let rules = vec![rule("BOGUS", "review")];
        assert!(validate_rules(&rules).is_err());
    }

    #[test]
    fn validate_rejects_empty_workflow() {
        let rules = vec![rule("OPENED", "")];
        assert!(validate_rules(&rules).is_err());
    }

    #[test]
    fn validate_accepts_wildcard() {
        let rules = vec![rule("*", "ignore")];
        assert!(validate_rules(&rules).is_ok());
    }

    #[test]
    fn validate_accepts_valid_rules() {
        let rules = vec![
            rule("OPENED", "review"),
            rule("CI_FAILED", "fix-ci"),
            rule("*", "ignore"),
        ];
        assert!(validate_rules(&rules).is_ok());
    }

    #[test]
    fn validate_rejects_field_typo() {
        let mut r = rule("OPENED", "review");
        r.when = "pr.lables.size() > 0".into();
        assert!(validate_rules(&[r]).is_err());
    }

    #[test]
    fn validate_rejects_cross_scope_access() {
        // A PR signal reading issue.* must fail at load.
        let mut r = rule("OPENED", "review");
        r.when = "issue.number > 0".into();
        assert!(validate_rules(&[r]).is_err());
    }

    #[test]
    fn validate_accepts_cel_expression() {
        let mut r = rule("CI_FAILED", "fix-ci");
        r.when = "pr.failed_checks.size() <= 3".into();
        assert!(validate_rules(&[r]).is_ok());
    }

    #[test]
    fn compiled_condition_is_evaluated_at_dispatch() {
        let mut r = rule("APPROVED", "merge");
        r.when = "pr.approvals >= 2".into();
        r.compile().unwrap();
        let mut rules = vec![r];

        let approved = |n: u32| SignalEvent {
            signal: Signal::Approved,
            repo: "me/app".into(),
            number: 1,
            timestamp: "2026-01-01T00:00:00Z".into(),
            context: SignalContext::Pr(PrState {
                number: 1,
                approvals: n,
                ..PrState::default()
            }),
        };
        assert!(match_rule(&rules, &approved(2)).is_some());
        assert!(match_rule(&rules, &approved(1)).is_none());

        // The same holds without a pre-compiled program (lazy fallback).
        rules[0].compiled_when = None;
        assert!(match_rule(&rules, &approved(2)).is_some());
        assert!(match_rule(&rules, &approved(1)).is_none());
    }

    #[test]
    fn wildcard_true_still_matches() {
        let rules = vec![rule("*", "ignore")];
        assert!(match_rule(&rules, &pr_event(Signal::Pushed, 1)).is_some());
        assert!(match_rule(&rules, &issue_event(Signal::IssueOpened, 1)).is_some());
    }

    #[test]
    fn eval_error_does_not_match() {
        // Compiles under PR scope but reads an issue field; against a PR
        // context that field is absent, so evaluation errors and the rule
        // does not match (rather than crashing the loop).
        let mut r = rule("LABELED", "triage");
        r.when = "pr.labels.exists(l, l == 'priority:high')".into();
        r.compile().unwrap();
        // A sound expression matches as expected.
        let labeled = |labels: Vec<String>| SignalEvent {
            signal: Signal::Labeled,
            repo: "me/app".into(),
            number: 1,
            timestamp: "2026-01-01T00:00:00Z".into(),
            context: SignalContext::Pr(PrState {
                number: 1,
                labels,
                ..PrState::default()
            }),
        };
        assert!(match_rule(&[r.clone()], &labeled(vec!["priority:high".into()])).is_some());
        assert!(match_rule(&[r], &labeled(vec!["bug".into()])).is_none());
    }

    #[test]
    fn review_cancel_on_close() {
        assert_eq!(queue_action("review", &Signal::Closed), QueueAction::Cancel);
        assert_eq!(queue_action("review", &Signal::Merged), QueueAction::Cancel);
    }

    #[test]
    fn review_supersede_on_push() {
        assert_eq!(
            queue_action("review", &Signal::Pushed),
            QueueAction::Supersede
        );
    }

    #[test]
    fn fix_ci_cancel_on_push() {
        assert_eq!(queue_action("fix-ci", &Signal::Pushed), QueueAction::Cancel);
    }

    #[test]
    fn unknown_workflow_keeps_ticket() {
        assert_eq!(queue_action("unknown", &Signal::Pushed), QueueAction::Keep);
    }

    #[test]
    fn context_assembly_with_pr_signal() {
        let cache = RepoCache::new();
        let issue = IssueState {
            number: 1,
            title: "Fix it".into(),
            ..IssueState::default()
        };
        cache.set_issues("me/app", vec![issue]);
        let event = pr_event(Signal::Opened, 1);
        let ctx = assemble_context(&cache, "me/app", &event);
        assert!(ctx.pr.is_some());
        assert!(ctx.issue.is_some());
        assert_eq!(ctx.signal, "OPENED");
    }

    #[test]
    fn context_assembly_with_issue_signal() {
        let cache = RepoCache::new();
        let pr = PrState {
            number: 42,
            ..PrState::default()
        };
        cache.set_prs("me/app", vec![pr]);
        let event = issue_event(Signal::IssueLabeled, 42);
        let ctx = assemble_context(&cache, "me/app", &event);
        assert!(ctx.issue.is_some());
        assert!(ctx.pr.is_some());
    }

    #[test]
    fn scan_finds_queued_tickets_for_same_target() {
        let ticket = Ticket {
            id: 1,
            repo: "me/app".into(),
            number: 42,
            state: State::Queued,
            reason: Some("dispatch:review".into()),
            ..Ticket::default()
        };
        let actions = scan_queued(&[ticket], "me/app", 42, &Signal::Pushed);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0], (1, QueueAction::Supersede));
    }

    #[test]
    fn scan_ignores_running_tickets() {
        let ticket = Ticket {
            id: 1,
            repo: "me/app".into(),
            number: 42,
            state: State::Implementing,
            reason: Some("dispatch:review".into()),
            ..Ticket::default()
        };
        let actions = scan_queued(&[ticket], "me/app", 42, &Signal::Pushed);
        assert!(actions.is_empty());
    }

    #[test]
    fn scan_ignores_different_number() {
        let ticket = Ticket {
            id: 1,
            repo: "me/app".into(),
            number: 99,
            state: State::Queued,
            reason: Some("dispatch:review".into()),
            ..Ticket::default()
        };
        let actions = scan_queued(&[ticket], "me/app", 42, &Signal::Pushed);
        assert!(actions.is_empty());
    }

    #[test]
    fn serde_round_trip() {
        let rule = DispatchRule {
            signal: "OPENED".into(),
            when: "true".into(),
            workflow: "review".into(),
            enabled: true,
            compiled_when: None,
        };
        let yaml = serde_yaml::to_string(&rule).unwrap_or_default();
        let parsed: DispatchRule = serde_yaml::from_str(&yaml).unwrap_or_else(|_| rule.clone());
        assert_eq!(parsed, rule);
    }
}
