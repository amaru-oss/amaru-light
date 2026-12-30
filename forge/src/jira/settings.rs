//! How a project reaches its Jira server.

use serde::{Deserialize, Serialize};

/// Tickets of a project that live in Jira instead of GitHub issues; pull
/// requests still go to the GitHub repository.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JiraSettings {
    /// The Jira server, for example `https://issues.apache.org/jira`.
    pub url: String,
    /// The Jira project key, for example `CAMEL`.
    pub project: String,
    /// The environment variable holding a personal access token. Reading
    /// public issues needs none; commenting does.
    #[serde(default = "default_jira_token_env")]
    pub token_env: String,
    /// Sign in with this user name and the token as its password instead of
    /// sending the token as a bearer token.
    #[serde(default)]
    pub user: Option<String>,
    /// Extra issues `amaru serve` picks up, as a JQL condition, for example
    /// `assignee = currentUser() AND labels = amaru`.
    #[serde(default)]
    pub jql: Option<String>,
    /// Comment on the Jira issue when work starts, stops or has a pull
    /// request. Needs the token.
    #[serde(default = "yes")]
    pub comment: bool,
    /// Jira users whose comments reach the agent, next to the reporter, the
    /// assignee and Amaru, when `review.comments` is `trusted`. They are user
    /// names of this server (account ids on Jira Cloud): somebody else may
    /// have the name here that a reviewer has on GitHub, so
    /// `review.reviewers` does not count for Jira.
    #[serde(default)]
    pub trusted_users: Vec<String>,
}

impl JiraSettings {
    /// The token from the environment, or set on the web page as a secret
    /// of that name, when one is set.
    pub fn token(&self) -> Option<String> {
        amaru_support::process::env_var(&self.token_env)
    }

    /// The Jira key of an issue number, for example `CAMEL-12345`.
    pub fn key(&self, number: u64) -> String {
        format!("{}-{number}", self.project)
    }

    /// The web page of the issue with this key.
    pub fn browse(&self, key: &str) -> String {
        format!("{}/browse/{key}", self.url.trim_end_matches('/'))
    }

    /// The issue number of a key of this project, `CAMEL-12345` or its
    /// browse URL.
    pub fn parse(&self, text: &str) -> Option<u64> {
        let text = text.trim().trim_end_matches('/');
        let key = text.rsplit('/').next().unwrap_or(text);
        let (project, number) = key.rsplit_once('-')?;
        if !project.eq_ignore_ascii_case(&self.project) {
            return None;
        }
        number.parse().ok()
    }
}

fn default_jira_token_env() -> String {
    "JIRA_TOKEN".into()
}

const fn yes() -> bool {
    true
}
