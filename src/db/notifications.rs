//! The notifications kept for the user, and when they are resolved.
//!
//! `src/notify.rs` decides what makes one. An event's is written with the
//! event. A ticket's alerts are also brought in step with the ticket and the
//! requests of its run at the end of each transaction that wrote them
//! ([`settle_written`]), so no way out of a state can leave an alert behind.
//!
//! What is read belongs to the daemon, not to a person: there is one API token
//! and no user accounts, so everyone who uses the page shares it. What was
//! resolved, or read and not updated since, is deleted after
//! [`notify::RETENTION_DAYS`] by the cron engine's tick, never an alert that
//! still waits, and never the events.

use super::{
    CronJob, Note, Store, decode, notices, now,
    workflows::{from_name, name, open_requests},
};
use crate::{
    notify::{self, Draft, Kind, Severity},
    ticket::{State, Ticket},
    workflow::records::Intervention,
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

/// Something the user should know.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Notification {
    pub id: i64,
    pub subject: String,
    /// The last event or cron log it took in: `event:<id>` or `cron_log:<id>`;
    /// `poll:0` for a signed-out agent that a poll found.
    pub source: String,
    pub kind: Kind,
    pub severity: Severity,
    pub title: String,
    pub description: Option<String>,
    pub ticket_id: Option<i64>,
    pub run_id: Option<i64>,
    pub step_id: Option<i64>,
    pub cron_job_id: Option<i64>,
    pub repo: Option<String>,
    /// How many times it happened.
    pub count: i64,
    pub created_at: String,
    pub updated_at: String,
    pub read_at: Option<String>,
    pub resolved_at: Option<String>,
}

/// Which notifications a list has.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NotificationFilter {
    #[default]
    All,
    /// What still waits for a person.
    ActionRequired,
    Errors,
    /// Successes and information.
    Activity,
}

impl NotificationFilter {
    const fn clause(self) -> &'static str {
        match self {
            Self::All => "1 = 1",
            Self::ActionRequired => "severity = 'action_required' AND resolved_at IS NULL",
            Self::Errors => "severity = 'error'",
            Self::Activity => "severity IN ('success', 'info')",
        }
    }
}

/// The table a source is in, and its id there.
type Source = (&'static str, i64);

const COLUMNS: &str = "id, subject, source, title, description, ticket_id, run_id, step_id,
    cron_job_id, repo, count, created_at, updated_at, read_at, resolved_at, kind, severity";

fn read(r: &Row<'_>) -> rusqlite::Result<(Notification, String, String)> {
    let row = Notification {
        id: r.get(0)?,
        subject: r.get(1)?,
        source: r.get(2)?,
        kind: Kind::Blocked,
        severity: Severity::Info,
        title: r.get(3)?,
        description: r.get(4)?,
        ticket_id: r.get(5)?,
        run_id: r.get(6)?,
        step_id: r.get(7)?,
        cron_job_id: r.get(8)?,
        repo: r.get(9)?,
        count: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
        read_at: r.get(13)?,
        resolved_at: r.get(14)?,
    };
    Ok((row, r.get(15)?, r.get(16)?))
}

fn select(c: &Connection, rest: &str, args: impl rusqlite::Params) -> Result<Vec<Notification>> {
    let mut stmt = c.prepare(&format!("SELECT {COLUMNS} FROM notifications {rest}"))?;
    stmt.query_map(args, read)?
        .map(|row| {
            let (mut n, kind, severity) = row?;
            n.kind = from_name(&kind)?;
            n.severity = from_name(&severity)?;
            Ok(n)
        })
        .collect()
}

fn unresolved(c: &Connection, subject: &str) -> Result<Option<Notification>> {
    let rest = "WHERE subject = ?1 AND resolved_at IS NULL";
    Ok(select(c, rest, [subject])?.pop())
}

/// Resolve what `subject` has open, whether or not it was read.
pub(super) fn resolve(c: &Connection, subject: &str) -> Result<()> {
    c.execute(
        "UPDATE notifications SET resolved_at = ?2 WHERE subject = ?1 AND resolved_at IS NULL",
        params![subject, now()],
    )?;
    Ok(())
}

fn insert(c: &Connection, d: &Draft, (table, id): Source) -> Result<()> {
    let (run, step) = d.run.unzip();
    c.execute(
        "INSERT INTO notifications (subject, source, kind, severity, title, description,
         ticket_id, run_id, step_id, cron_job_id, repo, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
        params![
            d.subject,
            format!("{table}:{id}"),
            name(d.kind)?,
            name(d.kind.severity())?,
            d.title,
            d.description,
            d.ticket,
            run,
            step.flatten(),
            d.cron_job,
            d.repo,
            now()
        ],
    )?;
    Ok(())
}

/// Write `d` over the open notification `old`. It is unread again only when the
/// user sees something else in it.
fn update(c: &Connection, old: &Notification, d: &Draft, source: &str, count: i64) -> Result<()> {
    let same = (&old.title, &old.description, old.severity)
        == (&d.title, &d.description, d.kind.severity());
    let (run, step) = d.run.unzip();
    c.execute(
        "UPDATE notifications SET source = ?2, kind = ?3, severity = ?4, title = ?5,
         description = ?6, ticket_id = ?7, run_id = ?8, step_id = ?9, count = ?10,
         updated_at = ?11, read_at = CASE WHEN ?12 THEN read_at END, repo = ?13
         WHERE id = ?1",
        params![
            old.id,
            source,
            name(d.kind)?,
            name(d.kind.severity())?,
            d.title,
            d.description,
            d.ticket,
            run,
            step.flatten(),
            count,
            now(),
            same,
            d.repo
        ],
    )?;
    Ok(())
}

/// Whether `subject` took in this source, or a later one, already.
fn taken(c: &Connection, subject: &str, (table, id): Source) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS (SELECT 1 FROM notifications WHERE subject = ?1
         AND source LIKE ?2 || ':%' AND CAST(substr(source, length(?2) + 2) AS INTEGER) >= ?3)",
        params![subject, table, id],
        |r| r.get(0),
    )?)
}

/// Take a notification in: a new one, or a change of the one its subject has.
fn apply(c: &Connection, d: &Draft, source: Source) -> Result<()> {
    if taken(c, &d.subject, source)? {
        return Ok(());
    }
    let Some(old) = unresolved(c, &d.subject)? else {
        return insert(c, d, source);
    };
    let at = format!("{}:{}", source.0, source.1);
    let outranked = d.minor || (d.kind.leads_to_block() && !old.kind.leads_to_block());
    if outranked {
        c.execute(
            "UPDATE notifications SET source = ?2 WHERE id = ?1",
            params![old.id, at],
        )?;
        return Ok(());
    }
    // A ticket ends once until it works again, though its run ends with it.
    let again = about_same(&old, d) && d.kind != Kind::Finished;
    update(c, &old, d, &at, if again { old.count + 1 } else { 1 })
}

/// Write the notification that a ticket's new event `id` makes, if any.
pub(super) fn event_recorded(c: &Connection, id: i64, ticket: i64, note: &Note<'_>) -> Result<()> {
    if !notify::may_tell(note.kind) {
        return Ok(());
    }
    let Some(ticket) = stored(c, ticket)? else {
        return Ok(());
    };
    let Some(mut draft) = notify::classify(note, &ticket) else {
        return Ok(());
    };
    let source = ("event", id);
    if draft.subject != notify::attention(ticket.id) || taken(c, &draft.subject, source)? {
        return apply(c, &draft, source);
    }
    let open = open_requests(c, ticket.id)?;
    let mut old = unresolved(c, &draft.subject)?;
    // The cause of the alert is gone, and this event is about another one.
    if old
        .take_if(|o| !o.kind.leads_to_block() && !holds(o, &ticket, &open))
        .is_some()
    {
        resolve(c, &draft.subject)?;
    }
    // A ticket blocked for a request of its run: the request says more.
    if draft.kind == Kind::Blocked
        && let Some(request) = notify::waiting(&ticket, &open).filter(|w| w.kind != Kind::Blocked)
    {
        draft = Draft {
            minor: old.is_some_and(|o| about_same(&o, &request)),
            ..request
        };
    }
    apply(c, &draft, source)
}

/// Whether both have one cause: the same step's, for a request of a run.
fn about_same(old: &Notification, d: &Draft) -> bool {
    old.kind == d.kind && old.step_id == d.run.and_then(|(_, step)| step)
}

/// Whether the cause of a ticket's alert is still there. An error is not one:
/// the ticket is blocked for it, or works again.
fn holds(alert: &Notification, ticket: &Ticket, open: &[Intervention]) -> bool {
    match alert.kind {
        Kind::Review => ticket.state == State::AwaitingReview,
        Kind::Blocked => ticket.state == State::Blocked,
        Kind::Approval | Kind::Input | Kind::Question | Kind::Unblock => {
            open.iter().any(|i| Some(i.step_id) == alert.step_id)
        }
        _ => false,
    }
}

/// The ticket as it is stored; none when there is no such row.
fn stored(c: &Connection, id: i64) -> Result<Option<Ticket>> {
    let row: Option<(String, i64)> = c
        .query_row(
            "SELECT data, version FROM tickets WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(data, version)| decode(&data, version))
        .transpose()
}

/// Bring the alerts of the tickets this transaction wrote in step with them.
pub(super) fn settle_written(c: &Connection, written: &notices::Teller) -> Result<()> {
    for ticket in written.tickets(c)? {
        settle(c, ticket)?;
    }
    Ok(())
}

/// Bring the alerts of a ticket in step with what it waits for now.
fn settle(c: &Connection, id: i64) -> Result<()> {
    let Some(ticket) = stored(c, id)? else {
        return Ok(());
    };
    if ticket.state != State::Done {
        resolve(c, &notify::finished(id))?;
    }
    let subject = notify::attention(id);
    let open = open_requests(c, id)?;
    let old = unresolved(c, &subject)?;
    let Some(now) = notify::waiting(&ticket, &open) else {
        return resolve(c, &subject);
    };
    if let Some(old) = old.filter(|o| holds(o, &ticket, &open)) {
        // Still blocked, for something else.
        let other = now.kind == Kind::Blocked && now.description != old.description;
        if other && old.kind == Kind::Blocked {
            update(c, &old, &now, &old.source, old.count)?;
        }
        return Ok(());
    }
    resolve(c, &subject)?;
    let last = "SELECT COALESCE(MAX(id), 0) FROM events WHERE ticket_id = ?1";
    let last = c.query_row(last, [id], |r| r.get(0))?;
    insert(c, &now, ("event", last))
}

/// Take in how the run `log` of a cron job ended: a failure is told, a success
/// resolves the failures before it.
pub(super) fn cron_finished(c: &Connection, log: i64, job: &CronJob, exit_code: i32) -> Result<()> {
    let source = ("cron_log", log);
    let repo = job.config["repo"].as_str().filter(|r| !r.is_empty());
    if let Some(draft) = notify::classify_cron(job.id, &job.name, repo, exit_code) {
        return apply(c, &draft, source);
    }
    let subject = notify::cron_failed(job.id);
    // Two runs of a job can overlap: a later one failed.
    if taken(c, &subject, source)? {
        return Ok(());
    }
    resolve(c, &subject)
}

impl Store {
    /// One alert for each ticket that waits for a person and has none: the ones
    /// from before there were notifications.
    pub(super) fn seed_notifications(&self) -> Result<()> {
        let missing: Vec<i64> = self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT t.id FROM tickets t
                 WHERE (t.state IN (?1, ?2) OR (t.state NOT IN (?3, ?4) AND EXISTS (
                   SELECT 1 FROM workflow_runs r JOIN interventions i ON i.run_id = r.id
                   WHERE r.ticket_id = t.id AND i.status = 'open')))
                 AND NOT EXISTS (SELECT 1 FROM notifications n
                   WHERE n.subject = 'ticket:' || t.id || ':attention' AND n.resolved_at IS NULL)
                 ORDER BY t.id",
            )?;
            let states = [
                State::AwaitingReview,
                State::Blocked,
                State::Done,
                State::Cancelled,
            ];
            let rows = stmt.query_map(states.map(State::as_str), |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?;
        for id in missing {
            // One ticket that cannot be read must not keep the daemon down.
            crate::scheduler::log_err(
                self.write(|c| settle(c, id)),
                &format!("ticket {id}: cannot tell what it waits for"),
            );
        }
        Ok(())
    }

    /// The newest notifications before the notification `before`.
    pub fn notifications(
        &self,
        filter: NotificationFilter,
        before: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Notification>> {
        let rest = format!(
            "WHERE {} AND (?1 IS NULL OR id < ?1) ORDER BY id DESC LIMIT ?2",
            filter.clause()
        );
        self.with(|c| select(c, &rest, params![before, limit]))
    }

    /// How many notifications nobody read.
    pub fn unread_notifications(&self) -> Result<i64> {
        let sql = "SELECT COUNT(*) FROM notifications WHERE read_at IS NULL";
        self.with(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
    }

    /// Mark a notification as read, which does not resolve it; none when there
    /// is no such notification.
    pub fn read_notification(&self, id: i64) -> Result<Option<Notification>> {
        self.write(|c| {
            c.execute(
                "UPDATE notifications SET read_at = ?2 WHERE id = ?1 AND read_at IS NULL",
                params![id, now()],
            )?;
            Ok(select(c, "WHERE id = ?1", [id])?.pop())
        })
    }

    /// Mark every notification up to `up_to` as read.
    pub fn read_notifications(&self, up_to: i64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE notifications SET read_at = ?2 WHERE id <= ?1 AND read_at IS NULL",
                params![up_to, now()],
            )?;
            Ok(())
        })
    }

    /// The agents with an unresolved sign-in alert, and the last ticket it is about;
    /// none when only a poll found the agent signed out.
    pub fn sign_in_alerts(&self) -> Result<Vec<(String, Option<i64>)>> {
        let kind = name(Kind::SignIn)?;
        let open = self.with(|c| select(c, "WHERE kind = ?1 AND resolved_at IS NULL", [kind]))?;
        let alerts = open.iter().filter_map(|n| {
            let agent = notify::signs_in(&n.subject)?;
            Some((agent.to_owned(), n.ticket_id))
        });
        Ok(alerts.collect())
    }

    /// Open the sign-in alert of an agent that a poll found signed out, or bring
    /// the text of the one it has in step.
    pub fn alert_signed_out(&self, agent: &str, detail: &str) -> Result<()> {
        let mut draft = notify::agent_signed_out(agent, Some(detail));
        self.write(|c| {
            if let Some(old) = unresolved(c, &draft.subject)? {
                if old.description == draft.description {
                    return Ok(());
                }
                draft.ticket = old.ticket_id;
                draft.repo.clone_from(&old.repo);
                return update(c, &old, &draft, &old.source, old.count);
            }
            // No event or log to name: a poll finds it again and again.
            insert(c, &draft, ("poll", 0))
        })
    }

    /// Resolve the sign-in alert of an agent.
    pub fn resolve_sign_in(&self, agent: &str) -> Result<()> {
        self.with(|c| resolve(c, &notify::sign_in(agent)))
    }

    /// Delete the notifications resolved before `before` (an RFC 3339
    /// timestamp), or read and not updated since, never an alert that still
    /// waits. Returns how many.
    pub fn prune_notifications(&self, before: &str) -> Result<usize> {
        self.with(|c| {
            Ok(c.execute(
                "DELETE FROM notifications WHERE (resolved_at < ?1
                 OR (read_at < ?1 AND updated_at < ?1))
                 AND (severity <> 'action_required' OR resolved_at IS NOT NULL)",
                [before],
            )?)
        })
    }
}

#[cfg(test)]
mod tests;
