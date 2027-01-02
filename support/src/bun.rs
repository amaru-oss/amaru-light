//! Installing a program from npm's registry with bun, without the rights of an
//! administrator. A CLI whose npm bin runs through bun (oh-my-pi) installs this
//! way instead of with [`npm`](crate::npm).

use crate::npm;
use std::{ffi::OsString, path::PathBuf};

/// Where bun installs when nothing else sets its prefix, under `HOME`.
pub const PREFIX: &str = ".bun";

/// The variable with the folder that bun installs into.
pub const PREFIX_VARIABLE: &str = "BUN_INSTALL";

fn line(words: &[&str], package: &str) -> Vec<String> {
    let words = words.iter().chain([&package]);
    words.map(|word| (*word).to_owned()).collect()
}

/// The command line that installs `package`, program first. Where there is no
/// bun, it gets bun from npm first: the package needs it to run, too.
pub fn install(package: &str) -> Vec<String> {
    let bun = npm::install("bun").join(" ");
    let script =
        format!("{{ command -v bun >/dev/null || {bun}; }} && bun install --global {package}");
    vec!["sh".to_owned(), "-c".to_owned(), script]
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
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    /// bun comes from npm only where it is missing, and a failed step fails
    /// the install.
    #[test]
    fn the_install_gets_bun_first_when_it_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let program = |name: &str, body: &str| {
            let path = dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        };
        let run = || {
            let line = install("some-cli");
            let out = Command::new("/bin/sh")
                .args(&line[1..])
                .env_clear()
                .env("PATH", dir.path())
                .output()
                .unwrap();
            let text = String::from_utf8(out.stdout).unwrap();
            (out.status.success(), text)
        };
        assert!(!run().0);
        let npm = "npm install --global --no-audit --no-fund bun\n";
        program("npm", "echo \"npm $*\"; exit 1");
        assert_eq!(run(), (false, npm.to_owned()));
        // An npm that works brings bun, which then installs the package.
        program("spare", "echo \"bun $*\"");
        let at = dir.path().display();
        program(
            "npm",
            &format!("echo \"npm $*\"; /bin/mv '{at}/spare' '{at}/bun'"),
        );
        let bun = "bun install --global some-cli\n";
        assert_eq!(run(), (true, format!("{npm}{bun}")));
        // Now bun is there, and npm is left alone.
        assert_eq!(run(), (true, bun.to_owned()));
    }

    #[test]
    fn the_prefix_is_in_the_home_directory_unless_one_is_set() {
        let home = |name: &str| (name == "HOME").then(|| "/home/me".into());
        assert_eq!(prefix(home), Some("/home/me/.bun".into()));
        let both = |name: &str| (name == PREFIX_VARIABLE || name == "HOME").then(|| "/a".into());
        assert_eq!(prefix(both), None);
        assert_eq!(prefix(|_| None), None);
    }
}
