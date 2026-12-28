//! Installing a program from npm without the rights of an administrator.

use std::{ffi::OsString, path::PathBuf};

/// Where npm installs when nothing else sets its prefix, under `HOME`.
pub const PREFIX: &str = ".local";

/// The variable with the folder that npm installs into.
pub const PREFIX_VARIABLE: &str = "NPM_CONFIG_PREFIX";

fn line(words: &[&str], package: &str) -> Vec<String> {
    let words = words.iter().chain([&package]);
    words.map(|word| (*word).to_owned()).collect()
}

/// The command line that installs `package`, program first.
pub fn install(package: &str) -> Vec<String> {
    let words = ["npm", "install", "--global", "--no-audit", "--no-fund"];
    line(&words, package)
}

/// The command line that uninstalls `package`, program first.
pub fn uninstall(package: &str) -> Vec<String> {
    line(&["npm", "uninstall", "--global"], package)
}

/// The prefix to give npm: `~/.local`, unless `variable` finds one that is set
/// already, or no home directory. It finds the variables that npm will have,
/// and none that is empty.
pub fn prefix(variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = [PREFIX_VARIABLE, "npm_config_prefix"];
    if set.iter().any(|name| variable(name).is_some()) {
        return None;
    }
    variable("HOME").map(|home| PathBuf::from(home).join(PREFIX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prefix_is_in_the_home_directory_unless_one_is_set() {
        let home = |name: &str| (name == "HOME").then(|| "/home/me".into());
        assert_eq!(prefix(home), Some("/home/me/.local".into()));
        for set in [PREFIX_VARIABLE, "npm_config_prefix"] {
            let both = |name: &str| (name == set || name == "HOME").then(|| "/a".into());
            assert_eq!(prefix(both), None, "{set}");
        }
        assert_eq!(prefix(|_| None), None);
    }
}
