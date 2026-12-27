//! A read-only turn: the agent reads the worktree and writes only its result in
//! `.amaru/`, for the review of a change that someone else wrote. Its own
//! shell reaches no network, and nothing the repository configures runs.
//!
//! Each driver's file says how its CLI does it, and [`super::Cli::read_only`]
//! whether it can. What the operator gives the agent stays: its instructions,
//! its account, and the MCP servers of its profile.

use super::{Turn, TurnResult};
use crate::{
    contract::{RESULT_FILE, REVIEW_FILE},
    settings::AgentSettings,
};
use std::path::{Path, PathBuf};

/// What a read-only turn works with. Paths are as the system resolves them,
/// which is how a CLI compares them.
#[derive(Clone, Debug)]
pub struct ReadOnly {
    pub worktree: PathBuf,
    /// The Git directory of the worktree, which lies outside of it.
    pub git_dir: PathBuf,
}

impl ReadOnly {
    pub fn new(worktree: &Path, git_dir: &Path) -> Self {
        let resolved = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        Self {
            worktree: resolved(worktree),
            git_dir: resolved(git_dir),
        }
    }
}

/// All that a CLI whose permissions name files lets the turn write. The files
/// Amaru wrote for it are not among them: the next reviewer reads them too.
pub(super) const WRITES: [&str; 2] = [REVIEW_FILE, RESULT_FILE];

/// Why a CLI did not start a read-only turn, by what it says then.
#[derive(Debug)]
pub struct Refusal {
    /// What it prints to stderr. Not what is in its stream, which the change
    /// under review can have a say in.
    pub says: &'static str,
    /// What an operator can do about it.
    /// Posted on the pull request: in the indicative, see `block_comment` in
    /// `src/lifecycle/mod.rs`.
    pub advice: &'static str,
}

/// What to do about the read-only turn that ended as `result`, when the CLI
/// refused to run it.
pub fn refused(refusals: &[Refusal], result: &TurnResult) -> Option<&'static str> {
    if result.succeeded() {
        return None;
    }
    let said = |r: &&Refusal| result.stderr.contains(r.says);
    refusals.iter().find(said).map(|r| r.advice)
}

/// A flag of a runtime's `args` that a read-only turn leaves out.
#[derive(Clone, Copy, Debug)]
pub(super) enum Flag {
    /// It stands alone.
    Alone(&'static str),
    /// One value follows it.
    One(&'static str),
    /// Values follow it up to the next flag.
    Many(&'static str),
}

impl Flag {
    const fn name(self) -> &'static str {
        match self {
            Self::Alone(name) | Self::One(name) | Self::Many(name) => name,
        }
    }

    /// Whether `arg` is this flag, alone or with its value attached.
    fn is(self, arg: &str) -> bool {
        let Some(rest) = arg.strip_prefix(self.name()) else {
            return false;
        };
        let short = !self.name().starts_with("--") && !matches!(self, Self::Alone(_));
        rest.is_empty() || rest.starts_with('=') || short
    }

    /// How many of the arguments in `rest`, which follow the flag, are its.
    fn values(self, rest: &[String]) -> usize {
        match self {
            Self::Alone(_) => 0,
            Self::One(_) => 1,
            Self::Many(_) => rest.iter().take_while(|a| !a.starts_with('-')).count(),
        }
    }
}

/// The runtime's own arguments for `turn`: a read-only one goes without those
/// of its `rights`, the flags that would give it more.
pub(super) fn own_args(turn: &Turn<'_>, settings: &AgentSettings, rights: &[Flag]) -> Vec<String> {
    match turn.read_only {
        Some(_) => without(&settings.args, rights),
        None => settings.args.clone(),
    }
}

/// `args` without `flags` and their values, also when written `--flag=value`
/// or, for a short one, `-fvalue`.
fn without(args: &[String], flags: &[Flag]) -> Vec<String> {
    let mut kept = Vec::new();
    let mut skip = 0;
    for (i, arg) in args.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        match flags.iter().find(|f| f.is(arg)) {
            Some(flag) if flag.name() != arg => {}
            Some(flag) => skip = flag.values(args.get(i + 1..).unwrap_or_default()),
            None => kept.push(arg.clone()),
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::Exit;

    fn owned(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn leaves_out_flags_with_their_values_and_keeps_the_rest() {
        let flags = [
            Flag::Alone("--yolo"),
            Flag::One("-s"),
            Flag::Many("--tools"),
        ];
        for (given, kept) in [
            (&["--yolo", "--keep", "x"][..], &["--keep", "x"][..]),
            (&["-s", "full", "--keep"], &["--keep"]),
            (&["-s=full", "x"], &["x"]),
            (&["-sfull", "x"], &["x"]),
            (
                &["--search", "--sfull", "-x"],
                &["--search", "--sfull", "-x"],
            ),
            (&["--tools", "A", "B", "--keep", "C"], &["--keep", "C"]),
            (&["--tools=A", "--keep"], &["--keep"]),
            (&["--keep", "-s"], &["--keep"]),
        ] {
            assert_eq!(without(&owned(given), &flags), owned(kept), "{given:?}");
        }
    }

    #[test]
    fn only_a_failed_turn_was_refused() {
        let refusals = [Refusal {
            says: "no sandbox",
            advice: "allow one",
        }];
        let ended = |code, stderr: &str| TurnResult {
            exit: Some(Exit::Code(code)),
            stderr: stderr.into(),
            ..TurnResult::default()
        };
        let refused = |result| refused(&refusals, &result);
        assert_eq!(refused(ended(1, "Error: no sandbox")), Some("allow one"));
        assert_eq!(refused(ended(1, "overloaded")), None);
        assert_eq!(refused(ended(0, "no sandbox")), None);
    }
}
