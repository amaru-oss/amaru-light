//! The review of the pull requests people open (`pr_review` in a project).

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// How Amaru reviews the pull requests that others open on the project.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct PrReviewSettings {
    /// Take the pull requests people open. Off, a review starts only when
    /// someone asks for one.
    pub enabled: bool,
    /// Take only the pull requests with one of these labels. Empty takes
    /// every pull request opened since the review was turned on.
    pub labels: Vec<String>,
    /// Who reviews, one after the other: runtimes of the daemon file or
    /// profiles (`profile:<id>`), whose roles say what each one looks at.
    /// Empty is the project's review agent.
    pub agents: Vec<String>,
    /// How many times one pull request is reviewed: each new push after a
    /// review starts the next round.
    pub max_rounds: Rounds,
    /// Let the review approve the pull request or request changes. Off, it
    /// only comments.
    pub verdict: bool,
}

impl PrReviewSettings {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Check what the types cannot. Whether the agents exist is the
    /// settings' to say.
    pub(super) fn validate(&self) -> Result<()> {
        if self.labels.iter().any(|l| l.trim().is_empty()) {
            bail!("pr_review.labels must not hold an empty label");
        }
        for (i, agent) in self.agents.iter().enumerate() {
            if self.agents.iter().take(i).any(|a| a == agent) {
                bail!("pr_review.agents names '{agent}' twice");
            }
        }
        Ok(())
    }

    /// Whether these labels of a pull request ask for its review.
    pub fn wants(&self, labels: &[String]) -> bool {
        self.labels.is_empty()
            || self
                .labels
                .iter()
                .any(|l| labels.iter().any(|have| have.eq_ignore_ascii_case(l)))
    }
}

/// How many rounds a review has: a number, or `unlimited`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounds {
    AtMost(u32),
    Unlimited,
}

const UNLIMITED: &str = "unlimited";

impl Default for Rounds {
    fn default() -> Self {
        Self::AtMost(1)
    }
}

impl Rounds {
    /// Whether another round may follow after `done` of them.
    pub const fn allows_after(self, done: u32) -> bool {
        match self {
            Self::AtMost(most) => done < most,
            Self::Unlimited => true,
        }
    }
}

impl Serialize for Rounds {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::AtMost(most) => ser.serialize_u32(*most),
            Self::Unlimited => ser.serialize_str(UNLIMITED),
        }
    }
}

impl<'de> Deserialize<'de> for Rounds {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(u32),
            Text(String),
        }
        match Raw::deserialize(de) {
            Ok(Raw::Number(most)) if most > 0 => Ok(Self::AtMost(most)),
            Ok(Raw::Text(text)) if text.trim() == UNLIMITED => Ok(Self::Unlimited),
            _ => Err(serde::de::Error::custom(
                "max_rounds must be 1 or more, or unlimited",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(yaml: &str) -> Result<PrReviewSettings> {
        let settings: PrReviewSettings = serde_yaml::from_str(yaml)?;
        settings.validate()?;
        Ok(settings)
    }

    #[test]
    fn one_round_of_comments_unless_told_otherwise() {
        let settings = read("enabled: true").unwrap();
        assert_eq!(settings.max_rounds, Rounds::AtMost(1));
        assert!(!settings.verdict);
        assert!(settings.wants(&[]), "no label asks for every pull request");
    }

    #[test]
    fn rounds_are_a_number_or_unlimited() {
        for (text, rounds) in [("2", Rounds::AtMost(2)), ("unlimited", Rounds::Unlimited)] {
            let settings = read(&format!("max_rounds: {text}")).unwrap();
            assert_eq!(settings.max_rounds, rounds);
            let again: PrReviewSettings =
                serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
            assert_eq!(again, settings, "the web page saves what it read");
        }
        for bad in ["0", "-1", "many", "1.5"] {
            let error = read(&format!("max_rounds: {bad}")).unwrap_err();
            assert!(error.to_string().contains("unlimited"), "{bad}: {error}");
        }
        assert!(!Rounds::AtMost(2).allows_after(2));
        assert!(Rounds::AtMost(2).allows_after(1));
        assert!(Rounds::Unlimited.allows_after(500));
    }

    #[test]
    fn one_of_its_labels_is_enough() {
        let settings = read("labels: [needs-review, security]").unwrap();
        assert!(settings.wants(&["Needs-Review".into(), "bug".into()]));
        assert!(!settings.wants(&["bug".into()]));
    }

    #[test]
    fn refuses_what_would_review_twice_or_never() {
        assert!(read("agents: [claude, claude]").is_err());
        assert!(read("labels: ['']").is_err());
        assert!(read("label: needs-review").is_err(), "an unknown key");
    }
}
