//! Dispatch rules at work: watch the open pull requests of each project that
//! has rules, tell what happened to them since the last poll, and adopt those
//! that a rule takes, through the same claim as a person's. Over all that
//! happened to one pull request since the last poll, the first rule that
//! takes one of its events decides.
//!
//! Only what the list of open pull requests says is read: one request a page,
//! which GitHub answers from its cache while nothing changed, and none for a
//! project without rules. What was seen stays in memory: the first listing
//! after a start, or after a project's first rule, only sets it, so that a
//! restart does not adopt every open pull request again.

use super::{Intake, Scheduler, lock, log, log_err};
use crate::{
    actions::{self, ClaimOpts, Claimed},
    db::dispatch::{DispatchRule, PullEvent, RuleAction},
    forge::Pull,
    lifecycle::Services,
    settings::ProjectSettings,
    ticket::{Goal, Kind},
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
    /// The last listing left it out. A listing of several pages can miss an
    /// open pull request when another closes between two pages, so it is
    /// forgotten only when the next listing leaves it out too: else it would
    /// read as opened when it comes back.
    missed: bool,
}

impl Seen {
    fn of(pull: &Pull) -> Self {
        Self {
            head_sha: pull.head_sha.clone(),
            labels: pull.labels.clone(),
            draft: pull.draft,
            missed: false,
        }
    }
}

/// What was seen of one project's open pull requests, by number.
pub(super) type Snapshot = HashMap<u64, Seen>;

/// How many polls in a row a claim that fails is tried again before the
/// change is given up: an error of GitHub usually passes, a wrong setting
/// does not.
const MAX_TRIES: u32 = 3;

/// A pull request at one head, and what a rule asked of it: the repository in
/// lower case, the number, the head and the action.
type Attempt = (String, u64, String, RuleAction);

/// The watch of every project: what was seen, and what was tried.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// By repository, in lower case; none for a project not listed yet.
    seen: HashMap<String, Snapshot>,
    /// The babysits refused because the bot cannot push to the pull request:
    /// not asked again until its head moves. Another action, such as a
    /// takeover, is still tried.
    refused: HashSet<Attempt>,
    /// The claims that failed otherwise, with how many times in a row.
    failed: HashMap<Attempt, u32>,
}

impl Watch {
    /// Forget the failed claims of pull request `number` of `repo` (lower case).
    fn forget_failures(&mut self, repo: &str, number: u64) {
        self.failed
            .retain(|(r, n, ..), _| r != repo || *n != number);
    }

    /// Forget what was tried on the pull requests of `repo` (lower case) that
    /// are no longer open: `open` are the numbers of those that are.
    fn keep_open(&mut self, repo: &str, open: &HashSet<u64>) {
        let kept = |(r, number, ..): &Attempt| r != repo || open.contains(number);
        self.refused.retain(kept);
        self.failed.retain(|a, _| kept(a));
    }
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

/// Keep in `seen` what `before` had of the pull requests that `pulls`, this
/// listing, left out for the first time (see [`Seen::missed`]).
fn keep_missed_once(before: &Snapshot, pulls: &[Pull], seen: &mut Snapshot) {
    for (number, was) in before {
        let listed = pulls.iter().any(|p| p.number == *number);
        if !was.missed && !listed && !seen.contains_key(number) {
            let missed = Seen {
                missed: true,
                ..was.clone()
            };
            seen.insert(*number, missed);
        }
    }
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

/// The rules that take one of `changes` of `pull`, in their order, each with
/// the first change it takes. The first decides, even to ignore it, whatever
/// order the changes came in.
pub(super) fn candidates(
    rules: &[DispatchRule],
    pull: &Pull,
    changes: &[Change],
) -> Vec<(DispatchRule, Change)> {
    let taken = |r: &DispatchRule| changes.iter().find(|c| matches(r, pull, c));
    rules
        .iter()
        .filter_map(|r| taken(r).map(|c| (r.clone(), c.clone())))
        .collect()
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
    /// To tell again at the next poll: this poll claimed enough, the claim
    /// failed, or a review ticket holds the pull request for now.
    Again,
    /// The babysit the rule asks for is refused: the next rule that takes
    /// the pull request decides.
    Refused,
}

/// Why a rule leaves a pull request.
#[derive(Clone, Copy)]
enum Taken {
    /// The bot's own, for this reason.
    Own(&'static str),
    /// A ticket works on it: its own, or an issue's that opened or adopted it.
    Claimed,
    /// A ticket reviews it; once the review ends, the rule may adopt it.
    Reviewed,
}

/// What became of a claim.
#[derive(Clone, Copy)]
enum Claim {
    Made,
    /// A babysit the bot cannot push for.
    Refused,
    Failed,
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

    /// Why `pull` is not to be adopted now, if it is not.
    fn taken(&self, pull: &Pull) -> Result<Option<Taken>> {
        if let Some(why) = own(self.svc, self.project, pull) {
            return Ok(Some(Taken::Own(why)));
        }
        let (store, repo) = (&self.svc.store, &self.project.repo);
        if let Some(ticket) = store.open_ticket(repo, &Kind::PullRequest, pull.number)? {
            let reviews = ticket.goal() == Goal::Review;
            return Ok(Some(if reviews {
                Taken::Reviewed
            } else {
                Taken::Claimed
            }));
        }
        let owner = store.pull_owner(repo, pull.number, 0)?;
        Ok(owner.map(|_| Taken::Claimed))
    }
}

/// Record on ticket `id` the rule and the change that made it.
fn record(svc: &Services, id: i64, rule: &DispatchRule, change: &Change) {
    let mut why = json!({ "rule_id": rule.id, "event": change.event.name() });
    if let Some(label) = &change.label {
        why["label"] = json!(label);
    }
    let recorded = svc.store.event(id, "DISPATCHED", &why);
    log_err(recorded, "cannot record why a dispatch rule adopted it");
}

/// Claim `pull` as `rule` says, as a person would, and record on the new
/// ticket why it exists.
async fn adopt(turn: &Turn<'_>, rule: &DispatchRule, pull: &Pull, change: &Change) -> Claim {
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
            record(svc, ticket.id, rule, change);
            Claim::Made
        }
        Ok(Claimed::Exists(_)) => Claim::Made,
        Err(e) => {
            log(&format!("{what}: a dispatch rule cannot adopt it: {e:#}"));
            if e.downcast_ref::<actions::CannotPush>().is_some() {
                Claim::Refused
            } else {
                Claim::Failed
            }
        }
    }
}

/// Leave a pull request that is `taken`, logging why when it opens: each push
/// of the bot's to its own would say it again.
fn leave(taken: Taken, change: &Change, what: &str) -> Acted {
    match taken {
        Taken::Own(why) => {
            if change.event == PullEvent::Opened {
                log(&format!("{what}: not adopted: {why}"));
            }
            Acted::Done
        }
        Taken::Claimed => Acted::Done,
        Taken::Reviewed => Acted::Again,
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
            } else if self.can_work(project) || !self.has_baseline(project) {
                // Else what happens meanwhile is told at the first poll that
                // can work. The first listing claims nothing, so it sets the
                // baseline even while the agents cannot work: what opens
                // meanwhile is then told, not taken for the baseline.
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

    /// Whether the open pull requests of `project` were listed once already.
    fn has_baseline(&self, project: &ProjectSettings) -> bool {
        let key = project.repo.to_lowercase();
        lock(&self.watched).seen.contains_key(&key)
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
        let mut open: HashSet<u64> = pulls.iter().map(|p| p.number).collect();
        let before = lock(&self.watched).seen.get(&key).cloned();
        let seen = match before {
            None => pulls.iter().map(|p| (p.number, Seen::of(p))).collect(),
            Some(before) => self.dispatch_changes(turn, &before, pulls).await?,
        };
        open.extend(seen.keys());
        let mut watch = lock(&self.watched);
        watch.keep_open(&key, &open);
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
            if let Acted::Again = self.decide(turn, pull, &changes(was, pull)).await? {
                now = was.cloned();
            }
            if now.as_ref() != was {
                // Its changes are over: what failed on them is not counted on.
                let key = turn.project.repo.to_lowercase();
                lock(&self.watched).forget_failures(&key, pull.number);
            }
            if let Some(now) = now {
                seen.insert(pull.number, now);
            }
        }
        keep_missed_once(before, &pulls, &mut seen);
        Ok(seen)
    }

    /// Act on `changes` of `pull` as the first rule that takes one of them
    /// says: rule order decides, not the order of the events. Only a refused
    /// babysit goes on to the next rule, so that a takeover may still run.
    async fn decide(&self, turn: &mut Turn<'_>, pull: &Pull, changes: &[Change]) -> Result<Acted> {
        for (rule, change) in candidates(&turn.rules, pull, changes) {
            match self.act(turn, pull, &rule, &change).await? {
                Acted::Refused => {}
                acted => return Ok(acted),
            }
        }
        Ok(Acted::Done)
    }

    /// Adopt `pull` as `rule`, which takes `change`, says to.
    async fn act(
        &self,
        turn: &mut Turn<'_>,
        pull: &Pull,
        rule: &DispatchRule,
        change: &Change,
    ) -> Result<Acted> {
        let what = turn.name(pull.number, change);
        if rule.action.adopt_mode().is_none() {
            log(&format!("{what}: a dispatch rule ignores it"));
            return Ok(Acted::Done);
        }
        // Kept until the label is taken off, as the intakes never claim what
        // one of them is on.
        if super::reviews::skipped(turn.project, &pull.labels) {
            return Ok(Acted::Again);
        }
        if let Some(taken) = turn.taken(pull)? {
            return Ok(leave(taken, change, &what));
        }
        let key = turn.project.repo.to_lowercase();
        let attempt = (key, pull.number, pull.head_sha.clone(), rule.action);
        if let Some(acted) = self.tried_already(&attempt, &what) {
            return Ok(acted);
        }
        if *turn.left == 0 {
            return Ok(Acted::Again);
        }
        *turn.left -= 1;
        let claim = adopt(turn, rule, pull, change).await;
        Ok(self.settle(attempt, claim, &what))
    }

    /// What to do with `attempt` when it was tried already: a refused babysit
    /// is not asked again, and a claim given up is not tried again while
    /// another change of the pull request asks for the same.
    fn tried_already(&self, attempt: &Attempt, what: &str) -> Option<Acted> {
        let watch = lock(&self.watched);
        if watch.refused.contains(attempt) {
            let why = "the bot cannot push to it at this head";
            log(&format!("{what}: not adopted: {why}"));
            return Some(Acted::Refused);
        }
        let given_up = watch.failed.get(attempt).is_some_and(|&t| t >= MAX_TRIES);
        given_up.then_some(Acted::Done)
    }

    /// Remember how the claim of `attempt` went: a refusal holds at this head,
    /// and another failure is tried again at the next polls, only so many.
    fn settle(&self, attempt: Attempt, claim: Claim, what: &str) -> Acted {
        let mut watch = lock(&self.watched);
        let tries = watch.failed.remove(&attempt).unwrap_or(0) + 1;
        match claim {
            Claim::Made => Acted::Done,
            Claim::Refused => {
                watch.refused.insert(attempt);
                Acted::Refused
            }
            Claim::Failed if tries < MAX_TRIES => {
                watch.failed.insert(attempt, tries);
                Acted::Again
            }
            Claim::Failed => {
                log(&format!("{what}: given up after {tries} failed claims"));
                // Kept, so that another change asking the same gives up too.
                watch.failed.insert(attempt, tries);
                Acted::Done
            }
        }
    }
}

#[cfg(test)]
mod tests;
