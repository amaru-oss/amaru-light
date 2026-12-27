//! The rights of the agents that review someone else's pull request
//! (`pr_review.access`): they read it, and write nothing but their review.

use super::{Job, blocked};
use crate::{
    agent::{ReadOnly, TurnResult, refused},
    settings::{DriverKind, ReviewAccess},
    ticket::Goal,
};
use anyhow::{Context, Result};
use std::path::Path;

/// The end of every refusal: the way to review as before. It says what happens,
/// not what to do, and so does what comes before it: see `block_comment`.
const OR_FULL: &str = "or once pr_review.access is set to full, which gives the reviewers all the rights of a coding agent while they read code nobody has checked yet";

impl Job<'_> {
    /// Whether this ticket's turns are read-only.
    fn is_read_only(&self) -> bool {
        let reviews = self.ticket.goal() == Goal::Review;
        let limited = self.project.pr_review.access == ReviewAccess::ReadOnly;
        reviews && limited
    }

    /// What a turn in `worktree` works with when it is read-only, else `None`.
    pub(super) fn read_only(&self, worktree: &Path) -> Option<ReadOnly> {
        let mirror = || self.svc.workspace.mirror(&self.target().upstream);
        self.is_read_only()
            .then(|| ReadOnly::new(worktree, &mirror()))
    }

    /// Refuse a read-only turn of a CLI that has no such mode.
    pub(super) fn can_be_read_only(&self, agent: &str, driver: DriverKind) -> Result<()> {
        let cli = driver.cli();
        if !self.is_read_only() || cli.read_only.is_some() {
            return Ok(());
        }
        Err(blocked(format!(
            "{} cannot review with read-only rights: Amaru knows no way to limit the CLI `{}`. The review can run once the reviewer is on another runtime, {OR_FULL}",
            self.reviewer_name(agent)?,
            cli.name
        )))
    }

    /// Leave nothing in `.amaru/` after a read-only turn that leads out of the
    /// worktree.
    pub(super) fn close_read_only(&self, worktree: &Path) -> Result<()> {
        if !self.is_read_only() {
            return Ok(());
        }
        let dir = worktree.join(".amaru");
        only_files(&dir).with_context(|| format!("cannot check {}", dir.display()))
    }

    /// Stop the ticket when the CLI refused to run read-only, which trying
    /// again does not change.
    pub(super) fn started_read_only(&self, driver: DriverKind, result: &TurnResult) -> Result<()> {
        if !self.is_read_only() {
            return Ok(());
        }
        let refusals = driver.cli().read_only.unwrap_or_default();
        match refused(refusals, result) {
            Some(advice) => Err(blocked(format!(
                "the reviewer could not start with read-only rights: {advice}. The review can run, with this ticket unblocked, once that is settled, {OR_FULL}"
            ))),
            None => Ok(()),
        }
    }

    /// What to add when a turn left no result: in a read-only one, an old CLI
    /// can be the reason.
    pub(super) fn no_result_hint(&self) -> String {
        match self.is_read_only() {
            true => format!(
                ". It ran with read-only rights, which an old version of its CLI may not know how to grant. The review can run once the CLI is updated, {OR_FULL}"
            ),
            false => String::new(),
        }
    }
}

/// Remove what is neither a file nor a directory under `dir`. A command in a
/// sandbox can leave a link there to a file it cannot read itself, and Amaru,
/// which can, would then read it as the review, or write through it.
fn only_files(dir: &Path) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            only_files(&entry.path())?;
        } else if !kind.is_file() {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_leads_out_of_the_worktree_goes() {
        let dir = tempfile::tempdir().unwrap();
        let (outside, amaru) = (dir.path().join("outside"), dir.path().join(".amaru"));
        std::fs::create_dir_all(amaru.join("context")).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("secret"), "x").unwrap();
        std::fs::write(amaru.join("result.json"), "{}").unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), amaru.join("review.md")).unwrap();
        std::os::unix::fs::symlink(&outside, amaru.join("context/dir")).unwrap();
        only_files(&amaru).unwrap();
        assert!(amaru.join("review.md").symlink_metadata().is_err());
        assert!(amaru.join("context/dir").symlink_metadata().is_err());
        assert!(amaru.join("result.json").exists());
        assert!(outside.join("secret").exists(), "what it led to stays");
    }
}
