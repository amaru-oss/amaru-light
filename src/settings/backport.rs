//! Backports of merged pull requests to other branches (`backport` in a project).

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Which merged pull requests Amaru puts on other branches too.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct BackportSettings {
    /// Take the pull requests that merge with a backport label. Off, a backport
    /// starts only when someone asks for one.
    pub enabled: bool,
    /// How a label asks for a backport: what follows the prefix is the branch, so
    /// that `backport/3.x` asks for one to `3.x`. Upper and lower case are the
    /// same in the prefix, not in the branch.
    pub label_prefix: String,
}

impl Default for BackportSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            label_prefix: "backport/".into(),
        }
    }
}

impl BackportSettings {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn validate(&self) -> Result<()> {
        if self.label_prefix.trim().is_empty() {
            bail!("backport.label_prefix must not be empty: every label would name a branch");
        }
        Ok(())
    }

    /// `labels` as the backport to `onto` has them: without those that ask for one
    /// to another branch, which must not choose its workflow.
    pub fn labels_for(&self, labels: &[String], onto: &str) -> Vec<String> {
        let other = |l: &String| {
            let named = self.branches(std::slice::from_ref(l));
            named.iter().any(|b| b != onto)
        };
        labels.iter().filter(|l| !other(l)).cloned().collect()
    }

    /// The branches that these labels ask for, each once.
    pub fn branches(&self, labels: &[String]) -> Vec<String> {
        let mut found = Vec::new();
        for label in labels {
            let prefix = label.get(..self.label_prefix.len());
            if !prefix.is_some_and(|p| p.eq_ignore_ascii_case(&self.label_prefix)) {
                continue;
            }
            let branch = label.get(self.label_prefix.len()..).unwrap_or_default();
            let branch = branch.trim().to_owned();
            if is_branch_name(&branch) && !found.contains(&branch) {
                found.push(branch);
            }
        }
        found
    }
}

/// Whether Git takes `name` for a branch, and nothing in it means something else
/// in a revision or a URL.
pub fn is_branch_name(name: &str) -> bool {
    let special = |c: char| c.is_whitespace() || c.is_control() || "~^:?*[\\#%".contains(c);
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock");
    !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains(special)
        && !name.contains("..")
        && !name.contains("@{")
        && name.split('/').all(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(labels: &[&str]) -> Vec<String> {
        let labels: Vec<String> = labels.iter().map(|l| (*l).into()).collect();
        BackportSettings::default().branches(&labels)
    }

    #[test]
    fn labels_name_the_branches() {
        let labels = [
            "bug",
            "backport/3.x",
            "Backport/release/2.X",
            "backport/3.x",
        ];
        assert_eq!(asked(&labels), ["3.x", "release/2.X"]);
    }

    #[test]
    fn a_label_that_names_no_branch_asks_for_nothing() {
        let labels = [
            "backport",
            "backport/",
            "backport/ ",
            "backport/3.x^",
            "backport/../main",
            "backport/a b",
            "backport/-f",
            "é",
        ];
        assert_eq!(asked(&labels), [""; 0]);
    }

    #[test]
    fn a_backport_has_no_label_for_another_branch() {
        let labels = ["bug", "backport/3.x", "backport/4.x"].map(str::to_owned);
        let kept = BackportSettings::default().labels_for(&labels, "4.x");
        assert_eq!(kept, ["bug", "backport/4.x"]);
    }

    #[test]
    fn the_prefix_is_the_projects() {
        let settings: BackportSettings =
            serde_yaml::from_str("{enabled: true, label_prefix: 'needs-backport '}").unwrap();
        settings.validate().unwrap();
        assert_eq!(settings.branches(&["needs-backport 4.0".into()]), ["4.0"]);
        let empty: BackportSettings = serde_yaml::from_str("label_prefix: ''").unwrap();
        assert!(empty.validate().is_err());
        assert!(serde_yaml::from_str::<BackportSettings>("prefix: x").is_err());
    }
}
