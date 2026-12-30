//! What each issue tracker answers about its issues.
//!
//! The daemon asks a project's [`IssueProvider`]
//! (`ProjectSettings::provider` in the daemon) instead of looking at
//! which tracker the project uses. Nothing here goes over the network: the
//! calls are [`super::TicketSource`]'s, which [`IssueProvider::connect`] sets up.

use super::{
    IssueRef, Kind, Trackers,
    github::GitHub,
    jira::{Jira, JiraSettings},
};
use amaru_support::http::HttpClient;
use std::{fmt, sync::Arc};

/// What the trackers are reached through.
#[derive(Clone, Debug)]
pub struct Clients {
    pub github: Arc<GitHub>,
    pub http: Arc<dyn HttpClient>,
}

/// A server a tracker signs in to by itself, apart from GitHub's `gh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Account<'a> {
    /// What the access checks call it, such as `jira`.
    pub id: &'static str,
    /// The tracker's name, such as `Jira`.
    pub tracker: &'static str,
    /// The project on that server, such as `CAMEL`.
    pub project: &'a str,
    /// The environment variable that holds the token.
    pub token_env: &'a str,
}

impl Account<'_> {
    /// How people read it: `Jira CAMEL`.
    pub fn label(&self) -> String {
        format!("{} {}", self.tracker, self.project)
    }
}

/// The tracker one project takes its issues from.
pub trait IssueProvider: Send + Sync + fmt::Debug {
    /// The kind of the tickets made from its issues.
    fn kind(&self) -> Kind;

    /// Its issue with this number.
    fn issue(&self, number: u64) -> IssueRef;

    /// Where the issues live when that is not the project's own repository:
    /// `Jira`, or `owner/name`.
    fn elsewhere(&self) -> Option<&str> {
        None
    }

    /// The GitHub repository whose issues Amaru labels for the project `repo`;
    /// `None` for a tracker without labels.
    fn labels_in<'a>(&'a self, repo: &'a str) -> Option<&'a str> {
        Some(repo)
    }

    /// The number of the issue `text` names in the tracker's own way, such
    /// as a Jira key. `owner/name#42` and GitHub URLs are not: they name a
    /// repository, which tells the project.
    fn parse(&self, _text: &str) -> Option<u64> {
        None
    }

    /// The web page of the issue with this key, for a tracker with keys.
    fn page(&self, _key: &str) -> Option<String> {
        None
    }

    /// Whether [`super::TicketSource::comments_since`] reads the answers people
    /// leave on an issue, so that one can resume its ticket.
    fn reads_answers(&self) -> bool;

    /// The account the tracker needs of its own.
    fn account(&self) -> Option<Account<'_>>;

    /// Whether the settings name `user` as somebody whose comments on any
    /// issue are trusted. The project's `reviewers` are GitHub logins, so
    /// they only count where the tracker's users are GitHub's too.
    fn trusts(&self, user: &str, reviewers: &[String]) -> bool {
        reviewers.iter().any(|r| r.eq_ignore_ascii_case(user))
    }

    /// The setting [`Self::trusts`] goes by.
    fn trusted_in(&self) -> &'static str {
        "review.reviewers"
    }

    /// Send the ticket calls of the project `repo` to this tracker. The
    /// issues of the project's own repository need nothing: they are what
    /// `trackers` reads by default.
    fn connect(&self, trackers: Trackers, _repo: &str, _clients: &Clients) -> Trackers {
        trackers
    }
}

/// The issues of the project's own GitHub repository.
#[derive(Clone, Copy, Debug)]
pub struct OwnIssues;

impl IssueProvider for OwnIssues {
    fn kind(&self) -> Kind {
        Kind::GitHub
    }

    fn issue(&self, number: u64) -> IssueRef {
        IssueRef::GitHub(number)
    }

    fn reads_answers(&self) -> bool {
        true
    }

    fn account(&self) -> Option<Account<'_>> {
        None
    }
}

/// The issues and pull requests of another GitHub repository.
#[derive(Clone, Copy, Debug)]
pub struct ExternalIssues<'a> {
    /// `owner/name`.
    pub from: &'a str,
}

impl IssueProvider for ExternalIssues<'_> {
    fn kind(&self) -> Kind {
        Kind::External(self.from.to_owned())
    }

    fn issue(&self, number: u64) -> IssueRef {
        IssueRef::External {
            repo: self.from.to_owned(),
            number,
        }
    }

    fn elsewhere(&self) -> Option<&str> {
        Some(self.from)
    }

    fn labels_in<'a>(&'a self, _repo: &'a str) -> Option<&'a str> {
        Some(self.from)
    }

    fn reads_answers(&self) -> bool {
        true
    }

    fn account(&self) -> Option<Account<'_>> {
        None
    }

    fn connect(&self, trackers: Trackers, repo: &str, clients: &Clients) -> Trackers {
        let source = (*clients.github).clone().with_pull_requests();
        trackers.redirect(repo, self.from, Arc::new(source))
    }
}

/// The issues of a Jira project.
#[derive(Clone, Copy, Debug)]
pub struct JiraIssues<'a>(pub &'a JiraSettings);

impl IssueProvider for JiraIssues<'_> {
    fn kind(&self) -> Kind {
        Kind::Jira
    }

    fn issue(&self, number: u64) -> IssueRef {
        IssueRef::Jira(self.0.key(number))
    }

    fn elsewhere(&self) -> Option<&str> {
        Some("Jira")
    }

    fn labels_in<'a>(&'a self, _repo: &'a str) -> Option<&'a str> {
        None
    }

    fn parse(&self, text: &str) -> Option<u64> {
        self.0.parse(text)
    }

    fn page(&self, key: &str) -> Option<String> {
        Some(self.0.browse(key))
    }

    fn reads_answers(&self) -> bool {
        false
    }

    fn account(&self) -> Option<Account<'_>> {
        Some(Account {
            id: "jira",
            tracker: "Jira",
            project: &self.0.project,
            token_env: &self.0.token_env,
        })
    }

    fn trusts(&self, user: &str, _reviewers: &[String]) -> bool {
        let mut trusted = self.0.trusted_users.iter();
        trusted.any(|t| t.eq_ignore_ascii_case(user))
    }

    fn trusted_in(&self) -> &'static str {
        "jira.trusted_users"
    }

    fn connect(&self, trackers: Trackers, repo: &str, clients: &Clients) -> Trackers {
        let source = Jira::new(self.0.clone(), Arc::clone(&clients.http));
        trackers.with(repo, Arc::new(source))
    }
}

mod links;
pub(crate) use links::PullRequestText;

#[cfg(test)]
mod tests;
