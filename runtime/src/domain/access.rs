//! Whether Runtime can reach what a project needs outside of this machine.

use super::{Answer, Diagnosis};

/// What a project needs of GitHub and of its issue tracker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    /// `owner/name`.
    pub repository: String,
    /// Where it pushes, when that is another repository.
    pub fork: Option<String>,
    pub issues: Issues,
    /// It labels the pull requests of others, which it reviews.
    pub labels_pulls: bool,
    /// It asks reviewers to look again.
    pub asks_again: bool,
    /// The login that is meant to do the work.
    pub bot: Option<String>,
}

/// Where the issues of a project are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issues {
    /// In its own repository.
    Here,
    /// In this other one.
    Of(String),
    Jira(JiraProject),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JiraProject {
    pub url: String,
    pub key: String,
    /// The name of the secret with the token.
    pub secret: String,
    pub user: Option<String>,
    /// It comments on the issues.
    pub comments: bool,
}

/// GitHub and the issue trackers. It asks them, and changes nothing there.
pub trait Forge: Send + Sync {
    /// Whether GitHub knows who Runtime is.
    fn signed_in(&self) -> Answer<'_, Diagnosis>;
    /// Whether that account can do what a project needs.
    fn reach<'a>(&'a self, needs: &'a Needs) -> Answer<'a, Vec<Diagnosis>>;
}
