//! Dispatch rules at work: watch the open pull requests of each project that
//! has rules, tell what happened to them since the last poll, and adopt those
//! that a rule takes, through the same claim as a person's.
//!
//! Only what the list of open pull requests says is read: one request a page,
//! which GitHub answers from its cache while nothing changed, and none for a
//! project without rules. What was seen stays in memory: the first listing
//! after a start, or after a project's first rule, only sets it, so that a
//! restart does not adopt every open pull request again.

use super::{Intake, Scheduler, lock, log, log_err};
use crate::{
    actions::{self, ClaimOpts, Claimed},
    db::dispatch::{DispatchRule, PullEvent},
    forge::Pull,
    lifecycle::Services,
    settings::ProjectSettings,
    ticket::Kind,
};
use anyhow::Result;
use serde_json::json;
use std::collections::{HashMap, HashSet};

/// The most pull requests the rules adopt in one poll, so that one rule cannot
/// flood the queue. The others are adopted at the next polls.
const MAX_PER_POLL: usize = 5;

/// What the last listing showed of an open pull request: what the events
/// compare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    head_sha: String,
    labels: Vec<String>,
    draft: bool,
}

impl Seen {
    fn of(pull: &Pull) -> Self {
        Self {
            head_sha: pull.head_sha.clone(),
            labels: pull.labels.clone(),
            draft: pull.draft,
        }
    }
}

/// What was seen of one project's open pull requests, by number.
pub(super) type Snapshot = HashMap<u64, Seen>;

/// The watch of every project: what was seen, and what was tried.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// By repository, in lower case; none for a project not listed yet.
    seen: HashMap<String, Snapshot>,
    /// The pull requests the rules tried to adopt, by repository (lower case),
    /// number and head: a claim that failed, such as a babysit where the bot
    /// cannot push, is not tried again until the head moves.
    tried: HashSet<(String, u64, String)>,
}

/// One event of a pull request, and the label it put on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub event: PullEvent,
    pub label: Option<String>,
}

impl Change {
    const fn of(event: PullEvent) -> Self {
        Self { event, label: None }
    }
}

fn has(labels: &[String], label: &str) -> bool {
    labels.iter().any(|l| l.eq_ignore_ascii_case(label))
}

/// What happened to `pull` since it was seen as `before`; none seen means it
/// was opened since. One opened with labels was labelled too, as GitHub tells
/// both; whether it is a draft is then no news.
pub(super) fn changes(before: Option<&Seen>, pull: &Pull) -> Vec<Change> {
    let labeled = |l: &String| Change {
        event: PullEvent::Labeled,
        label: Some(l.clone()),
    };
    let Some(before) = before else {
        let mut all = vec![Change::of(PullEvent::Opened)];
        all.extend(pull.labels.iter().map(labeled));
        return all;
    };
    let mut all = Vec::new();
    if before.head_sha != pull.head_sha {
        all.push(Change::of(PullEvent::Pushed));
    }
    let new = pull.labels.iter().filter(|l| !has(&before.labels, l));
    all.extend(new.map(labeled));
    if before.draft && !pull.draft {
        all.push(Change::of(PullEvent::ReadyForReview));
    }
    all
}

/// Whether `rule` takes `change` of `pull`.
fn matches(rule: &DispatchRule, pull: &Pull, change: &Change) -> bool {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let label = match (rule.event, &rule.label) {
        (PullEvent::Labeled, Some(l)) => change.label.as_deref().is_some_and(|c| same(c, l)),
        (PullEvent::Labeled, None) => false,
        (_, Some(l)) => has(&pull.labels, l),
        (_, None) => true,
    };
    rule.enabled
        && rule.event == change.event
        && label
        && (rule.authors.is_empty() || rule.authors.iter().any(|a| same(a, &pull.author)))
        && (rule.include_drafts || !pull.draft)
        && rule.base.as_ref().is_none_or(|b| *b == pull.base_ref)
}

/// The first rule that takes `change` of `pull`: it decides, even to ignore it.
pub(super) fn rule_for<'a>(
    rules: &'a [DispatchRule],
    pull: &Pull,
    change: &Change,
) -> Option<&'a DispatchRule> {
    rules.iter().find(|r| matches(r, pull, change))
}

/// Why `pull` is the bot's own, which no rule adopts: its branch is one the
/// bot names, or the bot opened it.
fn own(svc: &Services, project: &ProjectSettings, pull: &Pull) -> Option<&'static str> {
    let prefix = &project.branch_prefix;
    if !prefix.is_empty() && pull.head_ref.starts_with(prefix.as_str()) {
        return Some("its branch is one of the bot's");
    }
    let bot = svc.settings.daemon.bot_login.as_deref();
    bot.is_some_and(|b| pull.author.eq_ignore_ascii_case(b))
        .then_some("the bot opened it")
}

/// Whether the project can adopt pull requests at all: one whose issues live
/// elsewhere cannot (see `actions::claim`), so its rules cost no request.
fn adopts(project: &ProjectSettings) -> bool {
    project.provider().elsewhere().is_none()
}

/// What became of one change.
enum Acted {
    /// Handled, or nothing to do.
    Done,
    /// A claim it needs waits for the next poll: this poll claimed enough.
    Later,
}

/// One project's turn in a poll: its enabled rules, and how many claims the
/// poll has left.
struct Turn<'a> {
    svc: &'a Services,
    project: &'a ProjectSettings,
    rules: Vec<DispatchRule>,
    left: &'a mut usize,
}

impl Turn<'_> {
    /// `number` of the project, with the event, as the log names it.
    fn name(&self, number: u64, change: &Change) -> String {
        format!("{}#{number} ({})", self.project.repo, change.event.name())
    }

    /// Why `pull` is not to be adopted: it is the bot's own, or it has a ticket
    /// already, its own or an issue's that opened or adopted it.
    fn taken(&self, pull: &Pull) -> Result<Option<&'static str>> {
        if let Some(why) = own(self.svc, self.project, pull) {
            return Ok(Some(why));
        }
        let (store, repo) = (&self.svc.store, &self.project.repo);
        let ticket = store.open_ticket(repo, &Kind::PullRequest, pull.number)?;
        let claimed = ticket.is_some() || store.pull_owner(repo, pull.number, 0)?.is_some();
        Ok(claimed.then_some("it has a ticket"))
    }
}

/// Claim `pull` as `rule` says, as a person would, and record on the new
/// ticket why it exists.
async fn adopt(turn: &Turn<'_>, rule: &DispatchRule, pull: &Pull, change: &Change) {
    let what = turn.name(pull.number, change);
    let (svc, repo) = (turn.svc, &turn.project.repo);
    let url = svc.settings.daemon.github_url();
    let reference = format!("{url}/{repo}/pull/{}", pull.number);
    let opts = ClaimOpts {
        adopt_mode: rule.action.adopt_mode(),
        ..ClaimOpts::default()
    };
    match actions::claim(svc, &reference, opts).await {
        Ok(Claimed::Queued(ticket)) => {
            let how = rule.action.name();
            log(&format!("{what}: adopted by a dispatch rule ({how})"));
            let mut why = json!({ "rule_id": rule.id, "event": change.event.name() });
            if let Some(label) = &change.label {
                why["label"] = json!(label);
            }
            let recorded = svc.store.event(ticket.id, "DISPATCHED", &why);
            log_err(recorded, "cannot record why a dispatch rule adopted it");
        }
        Ok(Claimed::Exists(_)) => {}
        // Left to the person who set the rule: the log says why.
        Err(e) => log(&format!("{what}: a dispatch rule cannot adopt it: {e:#}")),
    }
}

impl Scheduler {
    /// Adopt the open pull requests that a project's rules take, in each
    /// project that has rules.
    pub(super) async fn dispatch_pulls(&self) -> Result<()> {
        if self.intake != Intake::Autonomous {
            return Ok(());
        }
        let svc = self.svc();
        let mut left = MAX_PER_POLL;
        for project in &svc.settings.projects {
            let mut rules = svc.store.dispatch_rules(&project.repo)?;
            rules.retain(|r| r.enabled);
            if rules.is_empty() || !adopts(project) {
                // A rule enabled later starts from what is open then.
                lock(&self.watched)
                    .seen
                    .remove(&project.repo.to_lowercase());
            } else if self.can_work(project) {
                // Else what happens meanwhile is told at the first poll that
                // can work.
                let svc = &svc;
                let left = &mut left;
                self.watch(&mut Turn {
                    svc,
                    project,
                    rules,
                    left,
                })
                .await?;
            }
        }
        Ok(())
    }

    /// List the open pull requests of the project and act on what happened to
    /// them since the last listing. A listing that fails keeps what was seen,
    /// so that the next one tells all that happened since.
    async fn watch(&self, turn: &mut Turn<'_>) -> Result<()> {
        let repo = &turn.project.repo;
        let pulls = match turn.svc.forge.open_pulls(repo).await {
            Ok(pulls) => pulls,
            Err(e) => {
                log(&format!("{repo}: cannot list pull requests: {e:#}"));
                return Ok(());
            }
        };
        let key = repo.to_lowercase();
        let before = lock(&self.watched).seen.get(&key).cloned();
        let seen = match before {
            None => pulls.iter().map(|p| (p.number, Seen::of(p))).collect(),
            Some(before) => self.dispatch_changes(turn, &before, pulls).await?,
        };
        let mut watch = lock(&self.watched);
        let open = |(r, number, _): &(String, u64, String)| *r != key || seen.contains_key(number);
        watch.tried.retain(open);
        watch.seen.insert(key, seen);
        Ok(())
    }

    /// Act on what happened to `pulls` since `before`, oldest first, and give
    /// back what is seen now. A pull request whose claim waits keeps what was
    /// seen of it, so that the next poll tells the same again.
    async fn dispatch_changes(
        &self,
        turn: &mut Turn<'_>,
        before: &Snapshot,
        mut pulls: Vec<Pull>,
    ) -> Result<Snapshot> {
        pulls.sort_by_key(|p| p.number);
        let mut seen = Snapshot::new();
        for pull in &pulls {
            let was = before.get(&pull.number);
            let mut now = Some(Seen::of(pull));
            for change in changes(was, pull) {
                if let Acted::Later = self.act(turn, pull, &change).await? {
                    now = was.cloned();
                    break;
                }
            }
            if let Some(now) = now {
                seen.insert(pull.number, now);
            }
        }
        Ok(seen)
    }

    /// Adopt `pull` if the first rule that takes `change` says to. One that
    /// was tried at this head is not tried again: a claim that failed, such as
    /// a babysit where the bot cannot push, waits for the next push.
    async fn act(&self, turn: &mut Turn<'_>, pull: &Pull, change: &Change) -> Result<Acted> {
        let Some(rule) = rule_for(&turn.rules, pull, change) else {
            return Ok(Acted::Done);
        };
        let what = turn.name(pull.number, change);
        if rule.action.adopt_mode().is_none() {
            log(&format!("{what}: a dispatch rule ignores it"));
            return Ok(Acted::Done);
        }
        if let Some(why) = turn.taken(pull)? {
            log(&format!("{what}: not adopted: {why}"));
            return Ok(Acted::Done);
        }
        let tried = (
            turn.project.repo.to_lowercase(),
            pull.number,
            pull.head_sha.clone(),
        );
        if lock(&self.watched).tried.contains(&tried) {
            return Ok(Acted::Done);
        }
        if *turn.left == 0 {
            return Ok(Acted::Later);
        }
        *turn.left -= 1;
        lock(&self.watched).tried.insert(tried);
        adopt(turn, rule, pull, change).await;
        Ok(Acted::Done)
    }
}

#[cfg(test)]
mod tests;
