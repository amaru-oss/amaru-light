//! Secrets: values that a person sets and that nobody reads back.

use super::Answer;
use chrono::{DateTime, Utc};
use std::fmt;

/// The name of a secret, which is also the name of the environment variable
/// that delivers it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SecretName(String);

impl SecretName {
    /// `None` when `name` is not a letter or `_`, and then letters, digits
    /// and `_`: at most 128 characters.
    pub fn new(name: &str) -> Option<Self> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let valid = (1..=128).contains(&name.len())
            && name.chars().all(allowed)
            && !name.starts_with(|c: char| c.is_ascii_digit());
        valid.then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SecretName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The value of a secret. It does not show itself in a log or an error.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue(String);

impl SecretValue {
    /// `None` when the value is empty or has more than 65536 characters.
    pub fn new(value: String) -> Option<Self> {
        let length = value.chars().take(65_537).count();
        (1..=65_536).contains(&length).then_some(Self(value))
    }

    /// The value itself, to store it sealed or to deliver it.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(hidden)")
    }
}

/// What anyone may know about a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretInfo {
    pub name: SecretName,
    pub updated_at: DateTime<Utc>,
}

/// Keeps secrets for the operator, who can set them and not read them.
pub trait KeepsSecrets: Send + Sync {
    /// Every secret, by name.
    fn list(&self) -> Answer<'_, Vec<SecretInfo>>;
    fn set<'a>(&'a self, name: &'a SecretName, value: &'a SecretValue) -> Answer<'a, SecretInfo>;
    /// Whether there was one to delete.
    fn delete<'a>(&'a self, name: &'a SecretName) -> Answer<'a, bool>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_of_environment_variables() {
        for name in ["GH_TOKEN", "_x", "a1"] {
            assert_eq!(SecretName::new(name).unwrap().as_str(), name);
        }
        for name in ["", "1A", "A-B", "A B", "É", &"A".repeat(129)] {
            assert!(SecretName::new(name).is_none(), "{name}");
        }
    }

    #[test]
    fn values_have_a_limit_and_stay_hidden() {
        assert!(SecretValue::new(String::new()).is_none());
        assert!(SecretValue::new("é".repeat(65_537)).is_none());
        let value = SecretValue::new("é".repeat(65_536)).unwrap();
        assert_eq!(format!("{value:?}"), "SecretValue(hidden)");
    }
}
