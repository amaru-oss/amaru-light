//! What the agents of a ticket must not have, and what a review must not say.
//!
//! A ticket's turn reads text that anyone can write, so no such turn gets the
//! tokens the daemon signs in with (`own_tokens`); the one exception is a turn
//! that writes tests for another repository, whose prompt drives `gh`, and it
//! keeps only the GitHub tokens (`GITHUB_TOKENS`), not the web page's own token
//! or other projects' tracker tokens. Scheduled agent jobs (`cron`) run a
//! prompt of the operator and keep all of them. On top of that, nothing a review
//! agent writes goes out while it holds a secret the daemon knows (the check for
//! secrets in outgoing text still applies to reviews only). Neither is a
//! sandbox: an agent runs as the daemon's user and can read what that user can,
//! and the project's checks run with the daemon's own environment.

use super::Services;
use crate::{
    process,
    web::{TOKEN_ENV, TOKEN_FILE},
};
use anyhow::{Context, Result};

/// The variables with the tokens of the daemon's own account on GitHub.
pub(crate) const GITHUB_TOKENS: [&str; 4] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];

/// How the name of a variable that holds a secret ends. The last one is AWS's
/// `AWS_BEARER_TOKEN_BEDROCK`.
const SECRET_NAMES: [&str; 5] = ["TOKEN", "KEY", "SECRET", "PASSWORD", "TOKEN_BEDROCK"];

/// A shorter value, such as `none` or `changeme`, is in too many texts.
const SHORTEST: usize = 12;

impl Services {
    /// The variables with the tokens the daemon acts with: on GitHub, on the
    /// projects' other trackers, and on its own web page.
    pub(super) fn own_tokens(&self) -> Vec<String> {
        let projects = self.settings.projects.iter();
        let trackers = projects.filter_map(|p| Some(p.provider().account()?.token_env.to_owned()));
        let mut names: Vec<String> = GITHUB_TOKENS.map(String::from).to_vec();
        names.push(TOKEN_ENV.to_owned());
        names.extend(trackers);
        names
    }

    /// The daemon's own tokens that a coding turn must not get (`own_tokens`).
    /// A turn that writes tests for another repository is the exception: its
    /// prompt drives `gh` against that repository, so it keeps the GitHub
    /// tokens, and only those. The web page's own token and other projects'
    /// tracker tokens stay withheld even then, since the test-writing prompt
    /// does not need them.
    pub(super) fn withheld_tokens(&self, writes_tests: bool) -> Vec<String> {
        let mut names = self.own_tokens();
        if writes_tests {
            names.retain(|n| !GITHUB_TOKENS.contains(&n.as_str()));
        }
        names
    }

    /// The name of a secret whose value is in `text`: one of the daemon's
    /// environment or a runtime's own, one stored on the web page, or the web
    /// page's own token.
    pub(super) fn secret_in(&self, text: &str) -> Result<Option<String>> {
        let mut known: Vec<(String, String)> = self.store.secret_values()?.into_iter().collect();
        for name in self.own_tokens() {
            known.extend(process::env_var(&name).map(|value| (name, value)));
        }
        let text_of = |v: std::ffi::OsString| v.into_string().ok();
        let own = std::env::vars_os().filter_map(|(n, v)| Some((text_of(n)?, text_of(v)?)));
        let runtimes = self.settings.daemon.agents.values();
        let own = own.chain(runtimes.flat_map(|a| a.env.clone()));
        known.extend(own.filter(|(name, _)| names_a_secret(name)));
        known.extend(self.web_token()?.map(|token| (TOKEN_ENV.to_owned(), token)));
        Ok(holds(text, &known))
    }

    /// The web page's token that the daemon made up itself, if it did.
    fn web_token(&self) -> Result<Option<String>> {
        let path = self.settings.state_dir().join(TOKEN_FILE);
        match std::fs::read_to_string(&path) {
            Ok(token) => Ok(Some(token)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }
}

fn names_a_secret(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    SECRET_NAMES.iter().any(|end| name.ends_with(end))
}

/// The name of the first of the `known` secrets whose value is in `text`.
fn holds(text: &str, known: &[(String, String)]) -> Option<String> {
    let found = known.iter().find(|(_, value)| {
        let value = value.trim();
        value.len() >= SHORTEST && text.contains(value)
    });
    found.map(|(name, _)| name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_whole_secret_and_no_short_value() {
        let known = [("SHORT_KEY", "none"), ("GH_TOKEN", " made-up-token-1\n")];
        let known = known.map(|(n, v)| (n.to_owned(), v.to_owned()));
        let found = |text| holds(text, &known);
        assert_eq!(found("see `made-up-token-1`."), Some("GH_TOKEN".into()));
        assert_eq!(found("there is none, and no made-up-token"), None);
    }

    #[tokio::test]
    async fn knows_a_runtimes_own_secrets_and_the_made_up_web_token() {
        let fake = crate::testing::Fake::new("").await;
        let found = |text| fake.svc.secret_in(text);
        // The runtime `other` has it in its `env`.
        assert_eq!(
            found("env: made-up-token").unwrap(),
            Some("GH_TOKEN".into())
        );
        let file = fake.svc.settings.state_dir().join(TOKEN_FILE);
        std::fs::write(&file, "made-up-by-amaru").unwrap();
        assert_eq!(found("made-up-by-amaru").unwrap(), Some(TOKEN_ENV.into()));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(found("made-up-by-amaru").unwrap(), None);
        // A token that cannot be read is not taken for none.
        std::fs::create_dir(&file).unwrap();
        assert!(found("nothing").is_err());
    }

    #[tokio::test]
    async fn a_test_writing_turn_keeps_only_the_github_tokens() {
        // A Jira project so `own_tokens` holds a non-GitHub tracker token too.
        let fake = crate::testing::Fake::jira().await;
        let coding = fake.svc.withheld_tokens(false);
        // An ordinary coding turn withholds every one of the daemon's tokens.
        assert!(coding.iter().any(|n| n == "GH_TOKEN"), "{coding:?}");
        assert!(coding.iter().any(|n| n == TOKEN_ENV), "{coding:?}");
        let jira = coding
            .iter()
            .find(|n| n.contains("JIRA"))
            .expect("a Jira tracker token")
            .clone();
        // A test-writing turn keeps the GitHub tokens, and only those: the web
        // page's own token and the Jira token stay withheld.
        let tests = fake.svc.withheld_tokens(true);
        assert!(!tests.iter().any(|n| n == "GH_TOKEN"), "{tests:?}");
        assert!(tests.iter().any(|n| n == TOKEN_ENV), "{tests:?}");
        assert!(tests.contains(&jira), "{tests:?}");
    }

    #[test]
    fn a_name_tells_which_variable_is_a_secret() {
        assert!(
            ["BOB_API_KEY", "gh_token", "AWS_BEARER_TOKEN_BEDROCK"].map(names_a_secret)
                == [true; 3]
        );
        assert!(["PATH", "AWS_WEB_IDENTITY_TOKEN_FILE"].map(names_a_secret) == [false; 2]);
    }
}
