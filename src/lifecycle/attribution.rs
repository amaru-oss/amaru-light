//! Whose names a ticket's commits carry (`attribution` in a project).

use super::{Job, blocked};
use crate::{
    forge::Identity,
    settings::Person,
    ticket::Goal,
    worktree::{PUSH_REMOTE, author_env},
};
use anyhow::Result;
use std::collections::BTreeMap;

impl Job<'_> {
    /// Who the new commits are by; `None` leaves it to the machine's Git.
    pub(super) async fn commit_author(&self) -> Result<Option<Identity>> {
        match &self.project.attribution.author {
            Some(author) => self.identity(author).await.map(Some),
            None => Ok(None),
        }
    }

    /// What makes the agent's commits those of the project's author. Nothing
    /// for a ticket that commits nothing. Looks the co-authors up too: a wrong
    /// login stops the ticket before the turn, not after it.
    pub(super) async fn author_env(&self) -> Result<BTreeMap<String, String>> {
        if self.ticket.goal() != Goal::Implement {
            return Ok(BTreeMap::new());
        }
        self.co_authors().await?;
        let author = self.commit_author().await?;
        Ok(author.as_ref().map(author_env).unwrap_or_default())
    }

    async fn co_authors(&self) -> Result<Vec<Identity>> {
        let mut people = Vec::new();
        for person in &self.project.attribution.co_authors {
            people.push(self.identity(person).await?);
        }
        Ok(people)
    }

    /// GitHub is asked once for each login while the daemon runs.
    async fn identity(&self, person: &Person) -> Result<Identity> {
        let login = match person {
            Person::Named(named) => {
                return Ok(Identity {
                    name: named.name.clone(),
                    email: named.email.clone(),
                });
            }
            Person::Login(login) => login,
        };
        let found = self.svc.forge.identity(login).await?;
        found.ok_or_else(|| {
            blocked(format!(
                "the project's `attribution` names the GitHub account `{login}`, which does not exist. The ticket can go on once the project's settings name another one and it is unblocked"
            ))
        })
    }

    /// Name the project's co-authors in the commits made since the last push.
    /// Called once the agent's turn is over and before the checks run, so that
    /// what is checked is what is pushed.
    pub(super) async fn name_co_authors(&self) -> Result<()> {
        let people = self.co_authors().await?;
        let worktree = self.worktree()?;
        let ws = &self.svc.workspace;
        // A half-done rebase is finished or aborted first, and comes back here.
        if people.is_empty() || ws.unfinished(&worktree).await?.is_some() {
            return Ok(());
        }
        let t = &self.ticket;
        let pushed = format!("refs/remotes/{PUSH_REMOTE}/{}", self.remote_branch()?);
        // Commits below the fork point are those of a parent that merged.
        let seen = [&t.remote_seen, &t.lease, &t.fork_point];
        let known: Vec<String> = seen
            .into_iter()
            .flatten()
            .cloned()
            .chain([pushed])
            .collect();
        let base = self.base_ref()?;
        if ws.add_co_authors(&worktree, &base, &known, &people).await? {
            self.log("named the co-authors in the new commits");
        }
        Ok(())
    }
}
