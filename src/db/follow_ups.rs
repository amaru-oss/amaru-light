//! The notes reviewers left in approvals and dismissed reviews, which a person may
//! follow up on.
//!
//! They are kept apart from the ticket row, like guidance: a person decides
//! about one while the ticket's job may save its own copy of the ticket.

use super::{Store, now};
use crate::forge::{Feedback, OpenedIssue};
use anyhow::{Context, Result};
use rusqlite::{Row, params};
use serde::Serialize;

/// What became of a note.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FollowUpStatus {
    /// Nobody decided about it yet.
    Open,
    /// A person asked to fix it in the pull request: from now on it is
    /// feedback for the agent.
    Fix,
    /// Its issue is being opened.
    Opening,
    /// It has an issue of its own.
    Issue,
    Dismissed,
}

impl FollowUpStatus {
    const ALL: [Self; 5] = [
        Self::Open,
        Self::Fix,
        Self::Opening,
        Self::Issue,
        Self::Dismissed,
    ];

    /// The name the store and the API use.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Fix => "fix",
            Self::Opening => "opening",
            Self::Issue => "issue",
            Self::Dismissed => "dismissed",
        }
    }
}

/// A note in an approval: a possible follow-up of the pull request.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct FollowUp {
    pub id: i64,
    pub at: String,
    /// The note, as it was when the daemon first read it.
    pub feedback: Feedback,
    pub status: FollowUpStatus,
    /// The issue opened for it, and its web page.
    pub issue: Option<String>,
    pub issue_url: Option<String>,
}

fn row(r: &Row<'_>) -> Result<FollowUp> {
    let feedback: String = r.get(2)?;
    let status: String = r.get(3)?;
    let known = FollowUpStatus::ALL
        .into_iter()
        .find(|s| s.as_str() == status);
    Ok(FollowUp {
        id: r.get(0)?,
        at: r.get(1)?,
        feedback: serde_json::from_str(&feedback)?,
        status: known.with_context(|| format!("unknown follow-up status {status:?}"))?,
        issue: r.get(4)?,
        issue_url: r.get(5)?,
    })
}

impl Store {
    /// Keep `notes` as possible follow-ups of the ticket, except those it has
    /// already. The ids of the new ones.
    pub fn add_follow_ups(&self, ticket: i64, notes: &[Feedback]) -> Result<Vec<String>> {
        self.write(|c| {
            let mut new = Vec::new();
            for note in notes {
                let added = c.execute(
                    "INSERT INTO follow_ups (ticket_id, feedback_id, at, feedback, status)
                     VALUES (?1, ?2, ?3, ?4, 'open') ON CONFLICT DO NOTHING",
                    params![ticket, note.id, now(), serde_json::to_string(note)?],
                )?;
                if added > 0 {
                    new.push(note.id.clone());
                }
            }
            Ok(new)
        })
    }

    /// The ticket's possible follow-ups, oldest first, whatever became of them.
    pub fn follow_ups(&self, ticket: i64) -> Result<Vec<FollowUp>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, at, feedback, status, issue, issue_url FROM follow_ups
                 WHERE ticket_id = ?1 ORDER BY id",
            )?;
            let rows = stmt.query_and_then([ticket], row)?;
            rows.collect()
        })
    }

    /// Change what becomes of a follow-up that is still `from`. False when it is
    /// not any more: someone else decided about it first.
    pub fn move_follow_up(
        &self,
        id: i64,
        from: FollowUpStatus,
        to: FollowUpStatus,
    ) -> Result<bool> {
        self.with(|c| {
            let changed = c.execute(
                "UPDATE follow_ups SET status = ?3 WHERE id = ?1 AND status = ?2",
                params![id, from.as_str(), to.as_str()],
            )?;
            Ok(changed > 0)
        })
    }

    /// Remember the issue that was opened for a follow-up.
    pub fn link_follow_up(&self, id: i64, issue: &OpenedIssue) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE follow_ups SET status = 'issue', issue = ?2, issue_url = ?3 WHERE id = ?1",
                params![id, issue.name, issue.url],
            )?;
            Ok(())
        })
    }

    /// Let people decide again about the follow-ups whose issue a daemon that
    /// stopped was opening: whether it was opened is not known.
    pub fn release_follow_ups(&self) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE follow_ups SET status = 'open' WHERE status = 'opening'",
                [],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::FeedbackKind;

    fn note(id: &str) -> Feedback {
        Feedback {
            id: id.into(),
            kind: FeedbackKind::Review,
            author: "ana".into(),
            author_is_bot: false,
            body: "a nit".into(),
            path: None,
            line: None,
            node_id: None,
            thread_node_id: None,
            outdated: None,
            thread_root: None,
            thread_resolved: false,
            on_pr: None,
            ci_run: None,
            review: Some(crate::forge::ReviewState::Approved),
            url: None,
        }
    }

    #[test]
    fn keeps_each_note_once_and_what_became_of_it() {
        use FollowUpStatus::{Dismissed, Open, Opening};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("amaru.db");
        let store = Store::open(&path).unwrap();
        let ticket = store.claim("me/app", 1, "t", crate::ticket::Origin::Manual);
        let ticket = ticket.unwrap().unwrap().id;
        let added = store.add_follow_ups(ticket, &[note("a"), note("b")]);
        assert_eq!(added.unwrap(), ["a", "b"]);
        let ids: Vec<i64> = (store.follow_ups(ticket).unwrap().iter())
            .map(|f| f.id)
            .collect();
        assert!(store.move_follow_up(ids[0], Open, Dismissed).unwrap());
        assert!(!store.move_follow_up(ids[0], Open, Opening).unwrap());
        assert!(store.move_follow_up(ids[1], Open, Opening).unwrap());
        drop(store);
        let store = Store::open(&path).unwrap();
        let added = store.add_follow_ups(ticket, &[note("b"), note("c")]);
        assert_eq!(added.unwrap(), ["c"]);
        store.release_follow_ups().unwrap();
        let now: Vec<_> = (store.follow_ups(ticket).unwrap().into_iter())
            .map(|f| (f.feedback, f.status))
            .collect();
        let want = [(note("a"), Dismissed), (note("b"), Open), (note("c"), Open)];
        assert_eq!(now, want);
    }
}
