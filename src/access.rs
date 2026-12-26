//! Whether the daemon can reach what one project needs: its GitHub
//! repository, the repository it pushes to, the account `gh` acts as and what
//! that account may do, and its Jira project.
//!
//! The scheduler runs it once a project has no report (the daemon started, or
//! its settings changed) and again after some hours; the web page runs it
//! after a project is saved and when a person clicks "Test connection". Never
//! per turn: it costs one to four `gh` calls (the repository, the fork, the
//! `tickets_from` repository, and who the account is), plus one Jira call for a
//! Jira project. It goes through the services' forge and trackers, so
//! it signs in exactly as the daemon does when it claims a ticket.

mod rights;

pub use rights::KnownRights;
pub(crate) use rights::uses_any;

use crate::{
    diagnostics::{Check, Status},
    forge::{Forge, Rights},
    lifecycle::Services,
    settings::ProjectSettings,
};
use serde::Serialize;
use std::time::{Duration, Instant};

/// How long a report stands before the scheduler checks again.
const RECHECK: Duration = Duration::from_secs(6 * 60 * 60);
/// The same for a report with a failed check, which may only be GitHub or
/// Jira being down.
const RECHECK_FAILED: Duration = Duration::from_secs(15 * 60);

/// The last access check of a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AccessReport {
    /// When it ran, as an RFC 3339 time.
    pub checked_at: String,
    pub checks: Vec<Check>,
}

/// Check one project's access now.
pub async fn check(svc: &Services, project: &ProjectSettings) -> AccessReport {
    let mut checks = github(svc, project).await;
    if let Some(check) = tracker(svc, project).await {
        checks.push(check);
    }
    AccessReport {
        checked_at: crate::db::now(),
        checks,
    }
}

/// What a check depends on: the project's settings and the bot account.
/// A report describes these only; once they change it is stale.
pub fn fingerprint(svc: &Services, project: &ProjectSettings) -> String {
    let settings = serde_json::to_string(project).unwrap_or_default();
    let bot = svc.settings.daemon.bot_login.as_deref().unwrap_or_default();
    format!("{bot}\n{settings}")
}

/// A check that started: its number and what it checked.
#[derive(Clone, Debug)]
pub struct Started {
    seq: u64,
    of: String,
}

/// The last report of each project, by lowercase repository, with the
/// number of the check that made it and what it checked. A check keeps its
/// report only when it started after every check and change already
/// recorded, so a slow, older check never replaces a newer one, and a
/// report is shown only while its project's settings are the ones checked.
#[derive(Debug, Default)]
pub struct Reports {
    next: u64,
    /// Checks numbered at or below this one started before a change to
    /// every project (a secret).
    floor: u64,
    by_repo: std::collections::HashMap<String, Kept>,
}

#[derive(Debug)]
struct Kept {
    /// Checks numbered at or below this one are older than the report, or
    /// than the change that dropped it.
    seq: u64,
    of: String,
    report: Option<AccessReport>,
    at: Instant,
}

impl Kept {
    /// Whether its report is too old to stand at `now`.
    fn stale(&self, now: Instant) -> bool {
        let failed = self
            .report
            .as_ref()
            .is_none_or(|r| !crate::diagnostics::ready(&r.checks));
        let stands = if failed { RECHECK_FAILED } else { RECHECK };
        now.saturating_duration_since(self.at) >= stands
    }
}

impl Reports {
    /// Number a check of the settings `of`, as it starts.
    pub const fn start(&mut self, of: String) -> Started {
        self.next += 1;
        Started { seq: self.next, of }
    }

    /// Keep `report` from the check `started`, unless a newer check or a
    /// change came since, or the settings `now` are no longer the ones
    /// checked (`None`: the project is gone). Says whether it was kept.
    pub fn finish(
        &mut self,
        repo: &str,
        started: Started,
        now: Option<&str>,
        report: AccessReport,
    ) -> bool {
        let repo = repo.to_lowercase();
        let newer = started.seq <= self.floor
            || self
                .by_repo
                .get(&repo)
                .is_some_and(|k| k.seq >= started.seq);
        if newer || now != Some(started.of.as_str()) {
            return false;
        }
        let kept = Kept {
            seq: started.seq,
            of: started.of,
            report: Some(report),
            at: Instant::now(),
        };
        self.by_repo.insert(repo, kept);
        true
    }

    /// The report of `repo`, while its settings are still `now`.
    pub fn get(&self, repo: &str, now: &str) -> Option<AccessReport> {
        let kept = self.by_repo.get(&repo.to_lowercase())?;
        (kept.of == now).then(|| kept.report.clone()).flatten()
    }

    /// Whether `repo`, whose settings are `now`, needs a check at `at`: it
    /// has no report of them, or an old one.
    pub fn due(&self, repo: &str, now: &str, at: Instant) -> bool {
        self.by_repo
            .get(&repo.to_lowercase())
            .is_none_or(|kept| kept.of != now || kept.stale(at))
    }

    /// Drop the report of `repo`, and the result of every check of it that
    /// is still running: its settings changed, or it was removed.
    pub fn forget(&mut self, repo: &str) {
        self.next += 1;
        let kept = Kept {
            seq: self.next,
            of: String::new(),
            report: None,
            at: Instant::now(),
        };
        self.by_repo.insert(repo.to_lowercase(), kept);
    }

    /// Drop every report, and the result of every running check: a secret,
    /// such as a token, changed.
    pub fn forget_all(&mut self) {
        self.next += 1;
        self.floor = self.next;
        self.by_repo.clear();
    }
}

fn error_text(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

/// What `forge` answered about the account's rights on a repository.
type Access = anyhow::Result<Option<Rights>>;

async fn github(svc: &Services, project: &ProjectSettings) -> Vec<Check> {
    let forge = svc.forge.as_ref();
    let bot = svc.settings.daemon.bot_login.as_deref();
    let upstream = learn(svc, &project.repo).await;
    let own = known(&upstream);
    let mut checks = vec![repo_check("github:repo", &project.repo, &upstream)];
    let push = match (&project.fork, upstream) {
        (None, Ok(Some(rights))) => Some(push_check(&project.repo, Ok(Some(rights)), false)),
        (None, _) => None,
        (Some(fork), _) => Some(push_check(fork, forge.repo_access(fork).await, true)),
    };
    checks.extend(push);
    let mut account = bot.map(str::to_owned);
    if let Some(bot) = bot {
        let login = forge.login().await;
        // The rights are those of the account `gh` acts as.
        if let Ok(login) = &login {
            account = Some(login.clone());
        }
        checks.push(bot_check(bot, login));
    }
    let mut issues = None;
    if let Some(repo) = rights::issues_elsewhere(project) {
        let access = learn(svc, &repo).await;
        issues = known(&access);
        checks.push(repo_check("github:issues", &repo, &access));
    }
    checks.extend(rights::warning(forge, project, account, own, issues).await);
    checks
}

/// Look up what the account may do on `repo`, and keep it for the calls that
/// need more than read access.
async fn learn(svc: &Services, repo: &str) -> Access {
    let access = svc.forge.repo_access(repo).await;
    if let Ok(Some(rights)) = access {
        svc.rights.learn(repo, rights);
    }
    access
}

/// The rights in an answer; `None` when it gives none.
fn known(access: &Access) -> Option<Rights> {
    access.as_ref().ok().copied().flatten()
}

/// The warning about what the account may not do on `project`'s repositories,
/// or why that cannot be told: what `amaru doctor` says of a project. It names
/// `account`, or the one `forge` acts as.
pub async fn rights_of(
    forge: &dyn Forge,
    project: &ProjectSettings,
    account: Option<String>,
) -> Vec<Check> {
    let mut answers = vec![(project.repo.clone(), forge.repo_access(&project.repo).await)];
    if let Some(repo) = rights::issues_elsewhere(project) {
        let access = forge.repo_access(&repo).await;
        answers.push((repo, access));
    }
    let upstream = answers.first().and_then(|(_, a)| known(a));
    let issues = answers.get(1).and_then(|(_, a)| known(a));
    let mut checks: Vec<Check> = answers
        .iter()
        .map(|(repo, access)| repo_check("github:repo", repo, access))
        .filter(|check| check.status != Status::Ok)
        .collect();
    checks.extend(rights::warning(forge, project, account, upstream, issues).await);
    checks
}

/// Whether `gh` can read `repo`: the project's own (`github:repo`), or the one
/// its issues are in (`github:issues`).
fn repo_check(id: &str, repo: &str, access: &Access) -> Check {
    let label = if id == "github:issues" {
        "Issue repository"
    } else {
        "GitHub repository"
    };
    match access {
        Ok(Some(_)) => Check::new(id, label, Status::Ok, repo),
        Ok(None) => {
            let detail = format!("{repo} not found, or the GitHub token cannot see it");
            Check::new(id, label, Status::Fail, &detail)
        }
        Err(e) => Check::new(id, label, Status::Fail, &error_text(e)),
    }
}

/// Whether the bot can push to `to`: the fork, or the repository itself.
fn push_check(to: &str, access: Access, fork: bool) -> Check {
    let (status, detail) = match access.map(|found| found.map(Rights::push)) {
        Ok(Some(true)) => (Status::Ok, format!("can push to {to}")),
        Ok(Some(false)) if fork => (Status::Fail, format!("cannot push to the fork {to}")),
        Ok(Some(false)) => (
            Status::Fail,
            format!("cannot push to {to}: set a fork, or give the bot write access"),
        ),
        Ok(None) => (
            Status::Warn,
            format!("the fork {to} does not exist yet: it is created on the first ticket"),
        ),
        Err(e) => (Status::Fail, error_text(&e)),
    };
    Check::new("github:push", "Push access", status, &detail)
}

/// Whether `gh` acts as the configured bot account.
fn bot_check(bot: &str, login: anyhow::Result<String>) -> Check {
    let label = "Bot account";
    match login {
        Ok(login) if login.eq_ignore_ascii_case(bot) => {
            Check::new("github:bot", label, Status::Ok, &login)
        }
        Ok(login) => {
            let detail = format!("gh acts as {login}, but bot_login is {bot}");
            Check::new("github:bot", label, Status::Warn, &detail)
        }
        Err(e) => Check::new("github:bot", label, Status::Warn, &error_text(&e)),
    }
}

/// The tracker's own server, when it signs in to one apart from GitHub.
async fn tracker(svc: &Services, project: &ProjectSettings) -> Option<Check> {
    let provider = project.provider();
    let account = provider.account()?;
    let label = account.label();
    Some(match svc.source.check_access(&project.repo).await {
        Ok(Some(text)) => Check::new(account.id, label, Status::Ok, &text),
        Ok(None) => {
            let detail = format!("the {} tracker is not loaded", account.tracker);
            Check::new(account.id, label, Status::Warn, &detail)
        }
        Err(e) => Check::new(account.id, label, Status::Fail, &error_text(&e)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        forge::{Issue, Selector, TicketSource, Trackers},
        testing::Fake,
    };
    use anyhow::Result;
    use async_trait::async_trait;
    use std::sync::Arc;

    /// A tracker whose sign-in answers with `answer`.
    struct Tracker(Result<Option<String>, String>);

    #[async_trait]
    impl TicketSource for Tracker {
        async fn eligible(&self, _: &str, _: &Selector) -> Result<Vec<Issue>> {
            Ok(Vec::new())
        }
        async fn milestone(&self, _: &str, _: &str) -> Result<Vec<Issue>> {
            Ok(Vec::new())
        }
        async fn issue(&self, _: &str, _: u64) -> Result<Issue> {
            anyhow::bail!("not needed")
        }
        async fn comment(&self, _: &str, _: u64, _: &str) -> Result<()> {
            Ok(())
        }
        async fn add_label(&self, _: &str, _: u64, _: &str) -> Result<()> {
            Ok(())
        }
        async fn remove_label(&self, _: &str, _: u64, _: &str) -> Result<()> {
            Ok(())
        }
        async fn check_access(&self, _: &str) -> Result<Option<String>> {
            self.0.clone().map_err(|e| anyhow::anyhow!(e))
        }
    }

    fn project(yaml: &str) -> ProjectSettings {
        serde_yaml::from_str(yaml).unwrap()
    }

    fn status(report: &AccessReport, id: &str) -> Option<Status> {
        report.checks.iter().find(|c| c.id == id).map(|c| c.status)
    }

    fn detail<'a>(report: &'a AccessReport, id: &str) -> &'a str {
        let check = report.checks.iter().find(|c| c.id == id).unwrap();
        &check.detail
    }

    #[tokio::test]
    async fn a_readable_repository_with_push_is_all_ok() {
        let fake = Fake::new("").await;
        let report = check(&fake.svc, &project("repo: org/app\nagent: claude\n")).await;
        assert_eq!(status(&report, "github:repo"), Some(Status::Ok));
        assert_eq!(status(&report, "github:push"), Some(Status::Ok));
        assert_eq!(status(&report, "github:bot"), None);
        assert_eq!(status(&report, "jira"), None, "no Jira check without Jira");
        assert_eq!(fake.forge.state().login_calls, 0, "no bot_login, no call");
    }

    #[tokio::test]
    async fn an_unreadable_repository_fails() {
        let fake = Fake::new("").await;
        fake.forge.state().unreadable_repos = vec!["org/app".into()];
        let report = check(&fake.svc, &project("repo: org/app\nagent: claude\n")).await;
        assert_eq!(status(&report, "github:repo"), Some(Status::Fail));
        assert!(detail(&report, "github:repo").contains("not found"));
        assert_eq!(status(&report, "github:push"), None);
    }

    #[tokio::test]
    async fn a_forge_error_fails_with_the_error() {
        let fake = Fake::new("").await;
        fake.forge.state().can_push_error = Some("HTTP 502: bad gateway".into());
        let report = check(&fake.svc, &project("repo: org/app\nagent: claude\n")).await;
        assert_eq!(status(&report, "github:repo"), Some(Status::Fail));
        assert!(detail(&report, "github:repo").contains("HTTP 502"));
    }

    #[tokio::test]
    async fn push_goes_to_the_fork_when_there_is_one() {
        let fake = Fake::new("").await;
        let with_fork = project("repo: org/app\nfork: bot/app\nagent: claude\n");
        // The bot may push to upstream but not to its fork.
        fake.forge.state().pushable_repos = vec!["org/app".into()];
        let report = check(&fake.svc, &with_fork).await;
        assert_eq!(status(&report, "github:push"), Some(Status::Fail));
        assert!(detail(&report, "github:push").contains("bot/app"));
        // A missing fork is made on the first ticket.
        fake.forge.state().unreadable_repos = vec!["bot/app".into()];
        let report = check(&fake.svc, &with_fork).await;
        assert_eq!(status(&report, "github:push"), Some(Status::Warn));
        // Without a fork, push goes to the repository itself.
        fake.forge.state().pushable_repos = vec!["else/app".into()];
        let report = check(&fake.svc, &project("repo: org/app\nagent: claude\n")).await;
        assert_eq!(status(&report, "github:push"), Some(Status::Fail));
    }

    #[tokio::test]
    async fn read_access_gives_one_warning_until_more_is_granted() {
        let fake = Fake::new("").await;
        fake.forge.state().pushable_repos = vec!["bot/app".into()];
        fake.forge.state().login = Some("bot".into());
        let forked = "repo: org/app\nfork: bot/app\nagent: claude\n";
        let report = check(&fake.svc, &project(forked)).await;
        assert_eq!(status(&report, "github:push"), Some(Status::Ok));
        assert_eq!(status(&report, "github:rights"), Some(Status::Warn));
        let text = detail(&report, "github:rights");
        assert!(
            text.starts_with(
                "bot has only read access to org/app, so Amaru adds no labels and does not ask"
            ),
            "{text}"
        );
        // `amaru doctor` says the same.
        let forge = fake.svc.forge.as_ref();
        let doctor = rights_of(forge, &project(forked), None).await;
        assert_eq!(doctor.len(), 1);
        assert_eq!(doctor[0].detail, text);
        // Triage access is enough.
        fake.forge.state().triage_repos = vec!["org/app".into()];
        let report = check(&fake.svc, &project(forked)).await;
        assert_eq!(status(&report, "github:rights"), None);
        assert!(!fake.svc.below_triage("Org/App").await, "learned again");
    }

    /// It names only what the project's settings have Amaru do.
    #[tokio::test]
    async fn the_warning_names_only_what_the_project_uses() {
        let fake = Fake::new("").await;
        fake.forge.state().pushable_repos = vec!["bot/app".into()];
        let forked = "repo: org/app\nfork: bot/app\nagent: claude\n";
        let quiet = format!("{forked}review: {{rerequest: false}}\n");
        let report = check(&fake.svc, &project(&quiet)).await;
        assert!(detail(&report, "github:rights").contains("adds no labels there"));
        // Jira's issues are not on GitHub: only review requests are missing.
        let jira = JIRA.replace("agent:", "fork: bot/app\nagent:");
        let report = check(&fake.svc, &project(&jira)).await;
        let only = "Amaru does not ask reviewers to look again there: grant it triage access";
        assert!(detail(&report, "github:rights").ends_with(only));
        let report = check(
            &fake.svc,
            &project(&format!("{jira}review: {{respond: false}}\n")),
        )
        .await;
        assert_eq!(status(&report, "github:rights"), None);
        // The labels it names are the ones it uses.
        for label in [
            crate::lifecycle::WORKING_LABEL,
            crate::lifecycle::BLOCKED_LABEL,
        ] {
            let report = check(&fake.svc, &project(forked)).await;
            assert!(detail(&report, "github:rights").contains(label));
        }
    }

    #[tokio::test]
    async fn the_repository_of_the_issues_is_checked_too() {
        let fake = Fake::new("").await;
        fake.forge.state().pushable_repos = vec!["org/app".into()];
        let from = project("repo: org/app\nagent: claude\ntickets_from: org/lib\n");
        let report = check(&fake.svc, &from).await;
        assert_eq!(status(&report, "github:issues"), Some(Status::Ok));
        let text = detail(&report, "github:rights");
        assert!(text.contains("read access to org/lib, so Amaru adds no labels there"));
        fake.forge.state().unreadable_repos = vec!["org/lib".into()];
        let report = check(&fake.svc, &from).await;
        assert_eq!(status(&report, "github:issues"), Some(Status::Fail));
        assert_eq!(status(&report, "github:rights"), None);
        let doctor = rights_of(fake.svc.forge.as_ref(), &from, None).await;
        assert_eq!(doctor.len(), 1);
        assert!(doctor[0].detail.starts_with("org/lib not found"));
    }

    #[tokio::test]
    async fn a_bot_login_mismatch_warns() {
        let fake = Fake::new("").await;
        let mut svc = Services::clone(&fake.svc);
        let mut settings = svc.settings.as_ref().clone();
        settings.daemon.bot_login = Some("amaru-bot".into());
        svc.settings = Arc::new(settings);
        let plain = project("repo: org/app\nagent: claude\n");
        fake.forge.state().login = Some("someone".into());
        let report = check(&svc, &plain).await;
        assert_eq!(status(&report, "github:bot"), Some(Status::Warn));
        assert!(detail(&report, "github:bot").contains("gh acts as someone"));
        // The account is asked once, also when a warning names it.
        let asked = fake.forge.state().login_calls;
        fake.forge.state().pushable_repos = vec!["bot/app".into()];
        let report = check(&svc, &plain).await;
        assert!(detail(&report, "github:rights").starts_with("someone has only read"));
        assert_eq!(fake.forge.state().login_calls, asked + 1);
        fake.forge.state().login = Some("Amaru-Bot".into());
        let report = check(&svc, &plain).await;
        assert_eq!(status(&report, "github:bot"), Some(Status::Ok));
    }

    fn with_tracker(fake: &Fake, answer: Result<Option<String>, String>) -> Services {
        let mut svc = Services::clone(&fake.svc);
        let default = Arc::clone(&svc.source);
        svc.source = Arc::new(Trackers::new(default).with("org/app", Arc::new(Tracker(answer))));
        svc
    }

    const JIRA: &str =
        "repo: org/app\nagent: claude\njira:\n  url: https://jira.example.org\n  project: APP\n";

    #[tokio::test]
    async fn a_jira_project_reports_its_sign_in() {
        let fake = Fake::new("").await;
        let svc = with_tracker(&fake, Ok(Some("signed in as bot, comments on".into())));
        let report = check(&svc, &project(JIRA)).await;
        assert_eq!(status(&report, "jira"), Some(Status::Ok));
        assert_eq!(detail(&report, "jira"), "signed in as bot, comments on");
    }

    #[tokio::test]
    async fn a_refused_jira_sign_in_fails_the_check() {
        let fake = Fake::new("").await;
        let svc = with_tracker(&fake, Err("error: 403\nbody".into()));
        let report = check(&svc, &project(JIRA)).await;
        assert_eq!(status(&report, "jira"), Some(Status::Fail));
        assert_eq!(detail(&report, "jira"), "error: 403");
    }

    #[tokio::test]
    async fn a_jira_project_saved_before_its_tracker_loads_gets_a_warning() {
        let fake = Fake::new("").await;
        let report = check(&fake.svc, &project(JIRA)).await;
        assert_eq!(status(&report, "jira"), Some(Status::Warn));
        assert_eq!(detail(&report, "jira"), "the Jira tracker is not loaded");
    }

    fn report(at: &str) -> AccessReport {
        AccessReport {
            checked_at: at.into(),
            checks: Vec::new(),
        }
    }

    #[test]
    fn a_check_is_due_without_a_report_and_sooner_after_a_failure() {
        let mut reports = Reports::default();
        let start = Instant::now();
        assert!(reports.due("org/app", "v1", start));
        let first = reports.start("v1".into());
        assert!(reports.finish("org/App", first, Some("v1"), report("ok")));
        let after = Instant::now();
        assert!(!reports.due("org/app", "v1", after));
        assert!(reports.due("org/app", "v2", after), "other settings");
        assert!(!reports.due("org/app", "v1", start + RECHECK_FAILED));
        assert!(reports.due("org/app", "v1", after + RECHECK));
        let mut failed = report("failed");
        failed.checks = vec![Check::new("github:repo", "x", Status::Fail, "HTTP 502")];
        let second = reports.start("v1".into());
        assert!(reports.finish("org/app", second, Some("v1"), failed));
        assert!(!reports.due("org/app", "v1", start));
        assert!(reports.due("org/app", "v1", Instant::now() + RECHECK_FAILED));
        reports.forget("org/app");
        assert!(reports.due("org/app", "v1", start));
    }

    #[test]
    fn a_report_is_kept_only_from_the_newest_check_of_the_settings_now() {
        let mut reports = Reports::default();
        let old = reports.start("v1".into());
        let new = reports.start("v1".into());
        assert!(reports.finish("org/App", new, Some("v1"), report("new")));
        assert!(!reports.finish("org/app", old, Some("v1"), report("old")));
        assert_eq!(reports.get("org/app", "v1").unwrap().checked_at, "new");
        // Settings that changed since hide the report.
        assert!(reports.get("org/app", "v2").is_none());
        // A check of settings that changed while it ran is not kept.
        let stale = reports.start("v1".into());
        assert!(!reports.finish("org/app", stale, Some("v2"), report("stale")));
        let gone = reports.start("v1".into());
        assert!(!reports.finish("org/app", gone, None, report("gone")));
        // A change drops the report and every check still running.
        let running = reports.start("v1".into());
        reports.forget("org/app");
        assert!(reports.get("org/app", "v1").is_none());
        assert!(!reports.finish("org/app", running, Some("v1"), report("x")));
        let other = reports.start("w".into());
        reports.forget_all();
        assert!(!reports.finish("org/other", other, Some("w"), report("x")));
        let after = reports.start("w".into());
        assert!(reports.finish("org/other", after, Some("w"), report("y")));
    }
}
