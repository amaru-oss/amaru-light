//! Installing a program from npm's registry with bun, without the rights of an
//! administrator. A CLI whose npm bin runs through bun (oh-my-pi) installs this
//! way instead of with [`npm`](crate::npm).

use std::{ffi::OsString, path::PathBuf};

/// Where bun installs when nothing else sets its prefix, under `HOME`.
pub const PREFIX: &str = ".bun";

/// The variable with the folder that bun installs into.
pub const PREFIX_VARIABLE: &str = "BUN_INSTALL";

fn line(words: &[&str], package: &str) -> Vec<String> {
    let words = words.iter().chain([&package]);
    words.map(|word| (*word).to_owned()).collect()
}

/// The command line that installs `package`, program first.
pub fn install(package: &str) -> Vec<String> {
    line(&["bun", "install", "--global"], package)
}

/// The command line that uninstalls `package`, program first.
pub fn uninstall(package: &str) -> Vec<String> {
    line(&["bun", "remove", "--global"], package)
}

/// The prefix to give bun: `~/.bun`, unless `variable` finds `BUN_INSTALL` set
/// already, or there is no home directory.
pub fn prefix(variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if variable(PREFIX_VARIABLE).is_some() {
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
        assert_eq!(prefix(home), Some("/home/me/.bun".into()));
        let both = |name: &str| (name == PREFIX_VARIABLE || name == "HOME").then(|| "/a".into());
        assert_eq!(prefix(both), None);
        assert_eq!(prefix(|_| None), None);
    }
}
