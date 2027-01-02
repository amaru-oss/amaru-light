//! Dispatch rules: which of a project's open pull requests Amaru adopts when
//! something happens to them (see `crate::scheduler` `watch`). A project keeps
//! a short ordered list of them, edited from the web page like its label →
//! workflow mappings.

use super::Store;
use crate::ticket::AdoptMode;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

/// Something that happened to an open pull request between two listings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullEvent {
    /// It was not open at the last listing.
    Opened,
    /// Its head moved.
    Pushed,
    /// It got a label it did not have.
    Labeled,
    /// It stopped being a draft.
    ReadyForReview,
}

impl PullEvent {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Pushed => "pushed",
            Self::Labeled => "labeled",
            Self::ReadyForReview => "ready_for_review",
        }
    }

    fn from_name(name: &str) -> Result<Self> {
        Ok(match name {
            "opened" => Self::Opened,
            "pushed" => Self::Pushed,
            "labeled" => Self::Labeled,
            "ready_for_review" => Self::ReadyForReview,
            other => bail!("unknown pull request event {other}"),
        })
    }
}

/// What a rule does with a pull request it matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    /// Adopt it and push to its own branch.
    Babysit,
    /// Adopt it and go on in a pull request of the bot's.
    Takeover,
    /// Leave it, and try no later rule on the events of this poll: a later
    /// event, such as a label added, can match another rule.
    Ignore,
}

impl RuleAction {
    /// How a claim adopts the pull request; none for a rule that ignores it.
    pub const fn adopt_mode(self) -> Option<AdoptMode> {
        match self {
            Self::Babysit => Some(AdoptMode::Babysit),
            Self::Takeover => Some(AdoptMode::Takeover),
            Self::Ignore => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Babysit => "babysit",
            Self::Takeover => "takeover",
            Self::Ignore => "ignore",
        }
    }

    fn from_name(name: &str) -> Result<Self> {
        Ok(match name {
            "babysit" => Self::Babysit,
            "takeover" => Self::Takeover,
            "ignore" => Self::Ignore,
            other => bail!("unknown dispatch action {other}"),
        })
    }
}

const fn yes() -> bool {
    true
}

/// One rule of a project. Labels and logins compare without case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchRule {
    /// Given when it is saved; `None` for a rule the page adds.
    #[serde(default)]
    pub id: Option<i64>,
    pub event: PullEvent,
    /// The label a `labeled` event must put on; for the other events, a label
    /// the pull request must have.
    #[serde(default)]
    pub label: Option<String>,
    /// Who must have opened it; anyone when empty.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Whether a draft matches too.
    #[serde(default)]
    pub include_drafts: bool,
    /// The branch it must merge into; any when none.
    #[serde(default)]
    pub base: Option<String>,
    pub action: RuleAction,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// `text` trimmed, or none when that leaves nothing.
fn given(text: Option<&String>) -> Option<String> {
    text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

impl DispatchRule {
    /// The rule as it is stored: trimmed, without empty filters, and refused
    /// when it cannot match anything.
    fn cleaned(&self, position: usize) -> Result<Self> {
        let label = given(self.label.as_ref());
        if self.event == PullEvent::Labeled && label.is_none() {
            bail!("rule {}: a labeled rule needs its label", position + 1);
        }
        Ok(Self {
            label,
            authors: self.authors.iter().filter_map(|a| given(Some(a))).collect(),
            base: given(self.base.as_ref()),
            ..self.clone()
        })
    }
}

type Row = (
    i64,
    String,
    Option<String>,
    String,
    bool,
    Option<String>,
    String,
    bool,
);

fn rule(
    (id, event, label, authors, include_drafts, base, action, enabled): Row,
) -> Result<DispatchRule> {
    Ok(DispatchRule {
        id: Some(id),
        event: PullEvent::from_name(&event)?,
        label,
        authors: serde_json::from_str(&authors)
            .with_context(|| format!("corrupt authors of dispatch rule {id}"))?,
        include_drafts,
        base,
        action: RuleAction::from_name(&action)?,
        enabled,
    })
}

fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
    ))
}

/// Store `r` as the rule at `position` of `repo`, with the id `id` or a new one.
/// Gives back its id.
fn insert(
    tx: &Connection,
    repo: &str,
    position: usize,
    id: Option<i64>,
    r: &DispatchRule,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO dispatch_rules (id, repo, position, event, label, authors,
            include_drafts, base, action, enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            repo,
            position,
            r.event.name(),
            r.label,
            serde_json::to_string(&r.authors)?,
            r.include_drafts,
            r.base,
            r.action.name(),
            r.enabled,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

impl Store {
    /// The rules of `repo`, in the order they are tried.
    pub fn dispatch_rules(&self, repo: &str) -> Result<Vec<DispatchRule>> {
        let rows = self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, event, label, authors, include_drafts, base, action, enabled
                 FROM dispatch_rules WHERE repo = ?1 ORDER BY position",
            )?;
            let rows = stmt.query_map([repo], read)?;
            Ok(rows.collect::<rusqlite::Result<Vec<Row>>>()?)
        })?;
        rows.into_iter().map(rule).collect()
    }

    /// Make exactly these the rules of `repo`, in this order, and give them
    /// back as saved. A rule keeps its id when it has one of this project's,
    /// so that the tickets it made still name it; the others get new ones.
    pub fn set_dispatch_rules(
        &self,
        repo: &str,
        rules: &[DispatchRule],
    ) -> Result<Vec<DispatchRule>> {
        let cleaned = rules
            .iter()
            .enumerate()
            .map(|(i, r)| r.cleaned(i))
            .collect::<Result<Vec<_>>>()?;
        self.write(|tx| {
            let mut stmt = tx.prepare("SELECT id FROM dispatch_rules WHERE repo = ?1")?;
            let own: Vec<i64> = stmt
                .query_map([repo], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            tx.execute("DELETE FROM dispatch_rules WHERE repo = ?1", [repo])?;
            let mut kept = Vec::new();
            for (position, r) in cleaned.iter().enumerate() {
                // Another project's id, or one given twice, is not taken over.
                let id = r.id.filter(|id| own.contains(id) && !kept.contains(id));
                kept.push(insert(tx, repo, position, id, r)?);
            }
            Ok(())
        })?;
        self.dispatch_rules(repo)
    }
}

#[cfg(test)]
mod tests;
