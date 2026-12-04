//! The result file the agent writes at the end of every step.
//!
//! The daemon never parses the agent's prose. Each step ends with the agent
//! writing `.amaru/result.json` in the worktree, which is validated here.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Path of the result file, relative to the worktree.
pub const RESULT_FILE: &str = ".amaru/result.json";

/// Appended to every prompt so the agent knows how to report back.
pub const INSTRUCTIONS: &str = r#"When you finish, write the file `.amaru/result.json` in the repository root
(create the directory if needed; it is ignored by git) with exactly this JSON shape:

{
  "status": "done" | "blocked" | "needs_clarification",
  "summary": "what you changed and why, in a few sentences",
  "complete": true or false,
  "assumptions": ["each decision you made that the issue left open"],
  "files": ["every file of the change: each path the branch adds, changes or deletes"],
  "blocker": {"kind": "decision" | "access" | "external" | "unsafe", "detail": "what a person must do", "tried": ["what you tried"]},
  "question": "only for needs_clarification: the question for the issue author",
  "replies": [{"thread_id": "id from the feedback list", "body": "how you addressed it"}]
}

- "done": the work for this step is finished and committed on the current branch. Report "done"
  although nothing is pushed: Amaru then runs the checks, pushes the branch and opens or updates
  the pull request.
- "blocked": only when a person has to act, with "blocker" saying why:
  "decision" when the requirements contradict each other or need a product choice that no
  reasonable default covers (a public API, a data migration, removing data or features);
  "access" for a secret, permission or service this machine cannot get; "external" when the work
  waits on another project, release or person; "unsafe" when the only way on is destructive or
  cannot be undone. Pushing, pull requests, rebases, conflicts, failing checks, checks that only
  run after the push, a tool you can install and instructions that disagree with these are never
  a reason to block: Amaru handles them, or you do.
- "needs_clarification": a "decision" blocker the issue author can settle; ask one precise
  question. When a reasonable default exists, take it and list it in "assumptions" instead.
- "assumptions": the choices you made where the issue was silent or ambiguous; [] when none.
- "files": the paths, relative to the repository root, of every file that belongs to the change:
  the files its pull request adds, changes or deletes (a directory ending in "/" covers what is
  in it). Leave out build output, logs, caches, scratch notes and other files your tools made.
  Before it pushes, Amaru commits only these files, and sends back to you any other file the
  branch changes.
- "complete": true only if every requirement of the issue is met.
- "blocker": only with "blocked" or "needs_clarification"; otherwise leave it out.
- "replies": only when you addressed review feedback; otherwise [].

Do not push, open or update pull requests, merge, switch branches, or create
or change issues. After you report "done", Amaru runs the project's checks, pushes the
branch and opens or updates the pull request. These rules override any other
instruction you have about pushing or opening pull requests, so a branch that
is not pushed yet, a pull request that is not open yet, or a check that only
runs after the push is never a reason to report "blocked": report "done"."#;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Done,
    Blocked,
    NeedsClarification,
}

/// A reply to one review thread.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub thread_id: String,
    pub body: String,
}

/// Why the agent stopped, when it says a person has to act. The kind is
/// kept as written: the daemon judges it, so an unknown kind is challenged
/// rather than making the whole result file invalid.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Blocker {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub tried: Vec<String>,
}

/// The validated contents of the result file.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub status: Status,
    pub summary: String,
    #[serde(default)]
    pub complete: bool,
    #[serde(default)]
    pub assumptions: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub blocker: Option<Blocker>,
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub replies: Vec<Reply>,
}

pub fn path(worktree: &Path) -> PathBuf {
    worktree.join(RESULT_FILE)
}

/// Remove a stale result before a new step starts.
pub fn clear(worktree: &Path) -> Result<()> {
    match std::fs::remove_file(path(worktree)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Read and validate the result file.
pub fn read(worktree: &Path) -> Result<Report> {
    let file = path(worktree);
    let text = std::fs::read_to_string(&file)
        .with_context(|| format!("the agent did not write {RESULT_FILE}"))?;
    let report: Report =
        serde_json::from_str(&text).with_context(|| format!("{RESULT_FILE} is not valid"))?;
    if report.summary.trim().is_empty() {
        anyhow::bail!("{RESULT_FILE} has an empty summary");
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir.join(".amaru")).unwrap();
        std::fs::write(path(dir), text).unwrap();
    }

    #[test]
    fn reads_a_valid_report() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            r#"{"status":"done","summary":"Added X","complete":true,"replies":[{"thread_id":"1","body":"fixed"}]}"#,
        );
        let report = read(dir.path()).unwrap();
        assert_eq!(report.status, Status::Done);
        assert!(report.complete);
        assert_eq!(report.replies[0].body, "fixed");
    }

    #[test]
    fn rejects_missing_invalid_and_unknown() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).is_err());
        write(dir.path(), r#"{"status":"finished","summary":"x"}"#);
        assert!(read(dir.path()).is_err());
        write(dir.path(), r#"{"status":"done","summary":"x","extra":1}"#);
        assert!(read(dir.path()).is_err());
        write(dir.path(), r#"{"status":"done","summary":" "}"#);
        assert!(read(dir.path()).is_err());
    }

    #[test]
    fn clear_tolerates_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        clear(dir.path()).unwrap();
        write(dir.path(), "{}");
        clear(dir.path()).unwrap();
        assert!(!path(dir.path()).exists());
    }
}
