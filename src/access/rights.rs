//! What the GitHub account may do on the repositories of a project.
//!
//! A bot that works through a fork often has only read access upstream.
//! Labels and review requests need triage access, so without it every ticket
//! would make calls that GitHub refuses. The rights are learned once per
//! repository, by the project's access check or by the first call that needs
//! them, and those calls are then left out. One warning says so instead of an
//! event on every ticket.

use crate::{
    diagnostics::{Check, Status},
    forge::{Forge, Rights},
    lifecycle::Services,
    scheduler::{lock, log},
    settings::ProjectSettings,
    ticket::Ticket,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};

/// The account's rights on each repository, by lowercase name, as last
/// learned. Lost on restart; every access check learns them again.
#[derive(Debug, Default)]
pub struct KnownRights(Mutex<Known>);

#[derive(Debug, Default)]
struct Known {
    by_repo: HashMap<String, Rights>,
    /// Repositories where a call that the rights allow failed.
    doubted: HashSet<String>,
}

impl KnownRights {
    fn get(&self, repo: &str) -> Option<Rights> {
        lock(&self.0).by_repo.get(&repo.to_lowercase()).copied()
    }

    pub(super) fn learn(&self, repo: &str, rights: Rights) {
        lock(&self.0).by_repo.insert(repo.to_lowercase(), rights);
    }

    /// Learn the rights on `repo` again before the next call that needs them,
    /// and check its project's access soon: a call that they allow failed.
    pub(crate) fn doubt(&self, repo: &str) {
        let repo = repo.to_lowercase();
        let mut known = lock(&self.0);
        known.by_repo.remove(&repo);
        known.doubted.insert(repo);
    }

    /// The repositories doubted since the last time this was asked, lowercase.
    pub(crate) fn take_doubted(&self) -> HashSet<String> {
        std::mem::take(&mut lock(&self.0).doubted)
    }

    /// Learn everything again: the account may be another one.
    pub(crate) fn clear(&self) {
        *lock(&self.0) = Known::default();
    }
}

impl Services {
    /// Whether the account is known not to be allowed to label items of `repo`
    /// and to request reviews there. When that cannot be learned the answer is
    /// no: the call itself is then made, and its failure recorded.
    pub(crate) async fn below_triage(&self, repo: &str) -> bool {
        self.known_rights(repo)
            .await
            .is_some_and(Rights::below_triage)
    }

    /// Whether the account is known not to be allowed to write to `repo`,
    /// which running its CI again needs. No when that cannot be learned, as
    /// for [`Self::below_triage`].
    pub(crate) async fn below_write(&self, repo: &str) -> bool {
        self.known_rights(repo)
            .await
            .is_some_and(Rights::below_write)
    }

    /// The rights on `repo`, asked once and then remembered. `None` when they
    /// cannot be learned.
    async fn known_rights(&self, repo: &str) -> Option<Rights> {
        if let Some(rights) = self.rights.get(repo) {
            return Some(rights);
        }
        match self.forge.repo_access(repo).await {
            Ok(rights) => {
                if let Some(rights) = rights {
                    self.rights.learn(repo, rights);
                }
                rights
            }
            Err(e) => {
                log(&format!(
                    "{repo}: cannot read what the account may do: {e:#}"
                ));
                None
            }
        }
    }

    /// Whether not to label what `ticket` works on: the account is known not to be
    /// allowed to, or several tickets may work on it. The backports of a pull
    /// request to several branches do, and a label would not say which it is about:
    /// taking the blocked one off for one would let the others go on.
    pub(crate) async fn cannot_label(&self, ticket: &Ticket) -> bool {
        if ticket.backport_to().is_some() {
            return true;
        }
        match self.label_repo(ticket) {
            Some(repo) => self.below_triage(&repo).await,
            None => false,
        }
    }

    /// A label call on `ticket` failed: doubt the rights that let it be made.
    pub(crate) fn doubt_label_rights(&self, ticket: &Ticket) {
        if let Some(repo) = self.label_repo(ticket) {
            self.rights.doubt(&repo);
        }
    }

    /// The GitHub repository that holds what `ticket` works on: its own for a
    /// pull request, the one its tracker reads for an issue. `None` for an
    /// issue that is not on GitHub.
    fn label_repo(&self, ticket: &Ticket) -> Option<String> {
        if ticket.on_pull() {
            return Some(ticket.repo.clone());
        }
        match self.settings.project(&ticket.repo) {
            Some(project) => project
                .provider()
                .labels_in(&ticket.repo)
                .map(str::to_owned),
            None => Some(ticket.repo.clone()),
        }
    }
}

/// The repository of `project`'s issues, when it is another one on GitHub.
pub(super) fn issues_elsewhere(project: &ProjectSettings) -> Option<String> {
    let provider = project.provider();
    let repo = provider.labels_in(&project.repo)?;
    (!repo.eq_ignore_ascii_case(&project.repo)).then(|| repo.to_owned())
}

/// Whether `project` labels or asks for reviews in one of `repos` (lowercase).
/// Several projects may share a repository.
pub(crate) fn uses_any(project: &ProjectSettings, repos: &HashSet<String>) -> bool {
    repos.contains(&project.repo.to_lowercase())
        || issues_elsewhere(project).is_some_and(|repo| repos.contains(&repo.to_lowercase()))
}

/// The warning for a `project` whose account is below triage on its repository
/// (`upstream`) or on the one its issues are in (`issues`), when Amaru needs
/// more there. It names `account`, or asks `forge` who it acts as. `None` when
/// nothing is missing.
pub(super) async fn warning(
    forge: &dyn Forge,
    project: &ProjectSettings,
    account: Option<String>,
    upstream: Option<Rights>,
    issues: Option<Rights>,
) -> Option<Check> {
    let below = |rights: Option<Rights>| rights.is_some_and(Rights::below_triage);
    let elsewhere = issues_elsewhere(project).filter(|_| below(issues));
    let own_issues = project.provider().labels_in(&project.repo) == Some(project.repo.as_str());
    let own_labels = below(upstream) && (own_issues || project.pr_review.enabled);
    let reviews = below(upstream) && project.review.respond && project.review.rerequest;
    let labels = own_labels || elsewhere.is_some();
    let what = match (labels, reviews) {
        (true, true) => "adds no labels and does not ask reviewers to look again",
        (true, false) => "adds no labels",
        (false, true) => "does not ask reviewers to look again",
        (false, false) => return None,
    };
    let own = (own_labels || reviews).then(|| project.repo.clone());
    let repos: Vec<String> = own.into_iter().chain(elsewhere).collect();
    let account = match account {
        Some(known) => known,
        // The warning is worth showing without the name.
        None => forge
            .login()
            .await
            .unwrap_or_else(|_| "the GitHub account".to_owned()),
    };
    let grant = if labels { GRANT_LABELS } else { GRANT };
    let detail = format!(
        "{account} has only read access to {}, so Amaru {what} there: {grant}",
        repos.join(" and ")
    );
    let label = "Labels and review requests";
    Some(Check::new("github:rights", label, Status::Warn, &detail))
}

const GRANT: &str = "grant it triage access";
/// The labels too: creating one, as the first use of it does, needs write.
const GRANT_LABELS: &str = "grant it triage access and create the labels amaru:working and \
                            amaru:blocked, or grant it write access";
