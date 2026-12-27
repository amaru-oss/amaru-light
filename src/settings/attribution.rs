//! Who a project's commits are by (`attribution` in a project).

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Whose names the commits of the agent and of Amaru carry. The bot stays
/// their committer. Without it, the author is that of the machine's Git.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct AttributionSettings {
    /// The author of new commits.
    pub author: Option<Person>,
    /// Each gets a `Co-authored-by` line in new commits.
    pub co_authors: Vec<Person>,
}

/// Someone a commit can name.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    untagged,
    expecting = "expected a GitHub login, or a name and an email"
)]
pub enum Person {
    /// A GitHub account: its public name, and the address that GitHub gives it
    /// for commits, which shows no other.
    Login(String),
    /// Exactly this name and address.
    Named(Named),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub name: String,
    pub email: String,
}

impl AttributionSettings {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn validate(&self) -> Result<()> {
        if let Some(author) = &self.author {
            author.validate("author")?;
        }
        for (i, person) in self.co_authors.iter().enumerate() {
            person.validate("co_authors")?;
            if self.co_authors.iter().take(i).any(|p| p.same(person)) {
                bail!("attribution.co_authors names '{}' twice", person.shown());
            }
        }
        Ok(())
    }
}

impl Person {
    fn shown(&self) -> &str {
        match self {
            Self::Login(login) => login,
            Self::Named(named) => &named.email,
        }
    }

    fn same(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
            && self.shown().eq_ignore_ascii_case(other.shown())
    }

    fn validate(&self, key: &str) -> Result<()> {
        match self {
            Self::Login(login) if !is_login(login) => bail!(
                "attribution.{key} '{login}' must be a GitHub login; for another address, give a name and an email"
            ),
            Self::Named(n) if !is_name(&n.name) => {
                bail!("attribution.{key} '{}' is not a name Git takes", n.name)
            }
            Self::Named(n) if !is_email(&n.email) => {
                bail!("attribution.{key} '{}' is not an email address", n.email)
            }
            _ => Ok(()),
        }
    }
}

/// A login, also of an app (`renovate[bot]`).
fn is_login(login: &str) -> bool {
    let name = login.strip_suffix("[bot]").unwrap_or(login);
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Git drops `<`, `>` and line ends, and refuses a name of punctuation alone.
fn is_name(name: &str) -> bool {
    let breaks = |c: char| c.is_control() || matches!(c, '<' | '>');
    name.trim() == name && name.chars().any(char::is_alphanumeric) && !name.contains(breaks)
}

fn is_email(email: &str) -> bool {
    let breaks = |c: char| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>');
    let parts = email.split_once('@');
    parts.is_some_and(|(user, host)| !user.is_empty() && !host.is_empty())
        && !email.contains(breaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(yaml: &str) -> Result<AttributionSettings> {
        let settings: AttributionSettings = serde_yaml::from_str(yaml)?;
        settings.validate()?;
        Ok(settings)
    }

    #[test]
    fn takes_logins_and_names_with_an_email() {
        let settings =
            read("author: octocat\nco_authors: ['renovate[bot]', {name: Ann B., email: a@b.org}]")
                .unwrap();
        assert_eq!(settings.author, Some(Person::Login("octocat".into())));
        assert_eq!(settings.co_authors[1].shown(), "a@b.org");
        assert!(read("{}").unwrap().is_default());
    }

    #[test]
    fn refuses_what_would_break_a_commit() {
        for bad in [
            "author: ''",
            "author: Ann B.",
            "author: ann@example.com",
            "author: {name: Ann}",
            "author: {name: Ann, email: a@b.org, login: ann}",
            "author: {name: '...', email: a@b.org}",
            "author: {name: \"Ann\\nCo-authored-by: x\", email: a@b.org}",
            "author: {name: Ann, email: 'a@b.org>'}",
            "author: {name: Ann, email: ann}",
            "co_authors: [ann, Ann]",
            "authors: ann",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
