//! Which events a person needs to know about.
//!
//! The rules only: pure functions from what happened to the notification it
//! makes, if any. `src/db/notifications.rs` keeps the notifications, in the
//! transaction of what caused them, and resolves them.

use crate::{
    db::Note,
    ticket::{Goal, State, Ticket},
    workflow::{
        plan::RunStatus,
        records::{Intervention, InterventionKind},
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

/// How long a notification is kept once it was resolved, or read and not
/// updated since.
pub const RETENTION_DAYS: i64 = 30;

/// Longest description kept, in characters: the page of the ticket has it all.
const MAX_DESCRIPTION: usize = 500;

/// What a notification asks of the user.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// It waits for a person until its cause goes away.
    ActionRequired,
    Error,
    Success,
    Info,
}

/// What a notification is about.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The ticket's pull request waits for a person's review.
    Review,
    /// A workflow step waits for an approval.
    Approval,
    /// A workflow step waits for its form.
    Input,
    /// A workflow step waits for answers.
    Question,
    /// A workflow step stopped.
    Unblock,
    /// The ticket is blocked for a reason of its own.
    Blocked,
    /// An agent is not signed in.
    SignIn,
    /// The ticket failed, and its retries are used up.
    Failed,
    /// The ticket's workflow ended in failure.
    RunFailed,
    /// The ticket is done.
    Finished,
    CronFailed,
}

impl Kind {
    pub const fn severity(self) -> Severity {
        match self {
            Self::Review
            | Self::Approval
            | Self::Input
            | Self::Question
            | Self::Unblock
            | Self::Blocked
            | Self::SignIn => Severity::ActionRequired,
            Self::Failed | Self::RunFailed | Self::CronFailed => Severity::Error,
            Self::Finished => Severity::Success,
        }
    }

    /// Whether it only comes before the block it leads to, which says more.
    pub const fn leads_to_block(self) -> bool {
        matches!(self, Self::Failed | Self::RunFailed)
    }

    const fn asks(kind: InterventionKind) -> Self {
        match kind {
            InterventionKind::Approval => Self::Approval,
            InterventionKind::Input => Self::Input,
            InterventionKind::Question => Self::Question,
            InterventionKind::Unblock => Self::Unblock,
        }
    }
}

/// A notification to keep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// What it is about: one unresolved notification exists for each.
    pub subject: String,
    pub kind: Kind,
    pub title: String,
    pub description: Option<String>,
    pub ticket: Option<i64>,
    /// The workflow run and step it belongs to.
    pub run: Option<(i64, Option<i64>)>,
    pub cron_job: Option<i64>,
    pub repo: Option<String>,
    /// It says nothing new when the subject has an alert already.
    pub minor: bool,
}

/// The subject of what a ticket waits for a person for.
pub fn attention(ticket: i64) -> String {
    format!("ticket:{ticket}:attention")
}

/// The subject of a ticket's end.
pub fn finished(ticket: i64) -> String {
    format!("ticket:{ticket}:finished")
}

/// The subject of an agent that has to sign in, whichever tickets wait for it.
pub fn sign_in(agent: &str) -> String {
    format!("agent:{agent}:sign_in")
}

/// The agent a [`sign_in`] subject is about.
pub fn signs_in(subject: &str) -> Option<&str> {
    subject.strip_prefix("agent:")?.strip_suffix(":sign_in")
}

/// The subject of a failing cron job.
pub fn cron_failed(job: i64) -> String {
    format!("cron:{job}:failed")
}

/// Whether an event of this kind can make a notification: most are the agent's
/// output, for which the ticket need not be read. A kind that is not listed
/// makes none: a new one is silent until someone decides otherwise.
pub fn may_tell(kind: &str) -> bool {
    matches!(
        kind,
        "STATE"
            | "INTERVENTION_OPENED"
            | "RUN_FINISHED"
            | "ERROR"
            | "AGENT_SIGNED_OUT"
            | "WAITING_FOR_SIGN_IN"
    )
}

/// The notification an event of `ticket` makes, of a kind that [`may_tell`].
pub fn classify(event: &Note<'_>, ticket: &Ticket) -> Option<Draft> {
    let payload = event.payload;
    let text = |key: &str| payload[key].as_str();
    match event.kind {
        "STATE" => reached(ticket, State::parse(text("to")?)?, event.run),
        "INTERVENTION_OPENED" => {
            let kind = named(&payload["kind"])?;
            Some(asks(ticket, kind, text("reason"), event.run))
        }
        "RUN_FINISHED" => run_ended(ticket, named(&payload["status"])?, text("why"), event.run),
        "ERROR" if payload.get("retry_in_secs") == Some(&Value::Null) => {
            let title = format!("{} failed", ticket.reference());
            Some(about(ticket, Kind::Failed, title, text("error")))
        }
        "AGENT_SIGNED_OUT" => Some(signed_out(ticket, text("agent")?, text("detail"))),
        // Most often the turn that found the agent signed out said so before.
        "WAITING_FOR_SIGN_IN" => Some(Draft {
            minor: true,
            ..signed_out(ticket, text("agent")?, None)
        }),
        _ => None,
    }
}

/// Whether `ticket` waits for a person in `AWAITING_REVIEW`. One that reviews a
/// pull request has posted its review, and waits for the author to push.
fn asks_for_review(ticket: &Ticket) -> bool {
    ticket.goal() != Goal::Review
}

fn reached(ticket: &Ticket, state: State, run: Option<(i64, Option<i64>)>) -> Option<Draft> {
    match state {
        State::AwaitingReview if asks_for_review(ticket) => Some(review(ticket, run)),
        State::Blocked => Some(blocked(ticket, run)),
        State::Done => Some(done(ticket, run)),
        _ => None,
    }
}

fn run_ended(
    ticket: &Ticket,
    status: RunStatus,
    why: Option<&str>,
    run: Option<(i64, Option<i64>)>,
) -> Option<Draft> {
    match status {
        RunStatus::Succeeded => Some(done(ticket, run)),
        RunStatus::Failed => {
            let title = format!("The workflow of {} failed", ticket.reference());
            Some(Draft {
                run,
                ..about(ticket, Kind::RunFailed, title, why)
            })
        }
        // A person ended it.
        _ => None,
    }
}

/// The notification a finished run of a cron job makes.
pub fn classify_cron(job: i64, name: &str, repo: Option<&str>, exit_code: i32) -> Option<Draft> {
    (exit_code != 0).then(|| Draft {
        subject: cron_failed(job),
        kind: Kind::CronFailed,
        title: format!("Cron job {name} failed"),
        // Not its output, which differs from run to run: the log has it.
        description: Some(format!("It ended with exit code {exit_code}.")),
        ticket: None,
        run: None,
        cron_job: Some(job),
        repo: repo.map(str::to_owned),
        minor: false,
    })
}

/// What `ticket` waits for a person for, from what is stored; `open` are the
/// open requests of its workflow run, newest first. A ticket blocked for one of
/// them has that request's reason.
pub fn waiting(ticket: &Ticket, open: &[Intervention]) -> Option<Draft> {
    let request = |i: &Intervention| {
        let run = Some((i.run_id, Some(i.step_id)));
        asks(ticket, i.kind, Some(&i.reason()), run)
    };
    match ticket.state {
        State::Blocked => {
            let mut open = open.iter();
            let asked = open.find(|i| ticket.reason.as_deref() == Some(&i.reason()));
            Some(asked.map_or_else(|| blocked(ticket, None), request))
        }
        State::AwaitingReview if asks_for_review(ticket) => Some(review(ticket, None)),
        State::Done | State::Cancelled => None,
        // Another branch of the workflow still works, or waits for a push.
        _ => open.first().map(request),
    }
}

fn named<T: DeserializeOwned>(value: &Value) -> Option<T> {
    T::deserialize(value).ok()
}

/// A draft about what a ticket waits for.
fn about(ticket: &Ticket, kind: Kind, title: String, description: Option<&str>) -> Draft {
    Draft {
        subject: attention(ticket.id),
        kind,
        title,
        description: description.map(cut).filter(|d| !d.is_empty()),
        ticket: Some(ticket.id),
        run: None,
        cron_job: None,
        repo: Some(ticket.repo.clone()),
        minor: false,
    }
}

fn review(ticket: &Ticket, run: Option<(i64, Option<i64>)>) -> Draft {
    // A discussion at rest has nothing to review: the agent replied and waits
    // for the next message.
    let waits = if ticket.is_discussion() {
        "has a reply"
    } else {
        "waits for a review"
    };
    let title = format!("{} {waits}", ticket.reference());
    Draft {
        run,
        ..about(ticket, Kind::Review, title, Some(&ticket.title))
    }
}

fn blocked(ticket: &Ticket, run: Option<(i64, Option<i64>)>) -> Draft {
    let title = format!("{} is blocked", ticket.reference());
    Draft {
        run,
        ..about(ticket, Kind::Blocked, title, ticket.reason.as_deref())
    }
}

fn done(ticket: &Ticket, run: Option<(i64, Option<i64>)>) -> Draft {
    let title = format!("{} is done", ticket.reference());
    Draft {
        subject: finished(ticket.id),
        run,
        ..about(ticket, Kind::Finished, title, Some(&ticket.title))
    }
}

fn asks(
    ticket: &Ticket,
    kind: InterventionKind,
    reason: Option<&str>,
    run: Option<(i64, Option<i64>)>,
) -> Draft {
    let what = match kind {
        InterventionKind::Approval => "waits for an approval",
        InterventionKind::Input => "waits for input",
        InterventionKind::Question => "waits for an answer",
        InterventionKind::Unblock => "is blocked",
    };
    let title = format!("{} {what}", ticket.reference());
    Draft {
        run,
        ..about(ticket, Kind::asks(kind), title, reason)
    }
}

fn signed_out(ticket: &Ticket, agent: &str, detail: Option<&str>) -> Draft {
    Draft {
        ticket: Some(ticket.id),
        repo: Some(ticket.repo.clone()),
        ..agent_signed_out(agent, detail)
    }
}

/// The notification of an agent that is signed out, whether or not a turn of a
/// ticket found it.
pub fn agent_signed_out(agent: &str, detail: Option<&str>) -> Draft {
    Draft {
        subject: sign_in(agent),
        kind: Kind::SignIn,
        title: format!("Agent {agent} is not signed in"),
        description: detail.map(cut).filter(|d| !d.is_empty()),
        ticket: None,
        run: None,
        cron_job: None,
        repo: None,
        minor: false,
    }
}

fn cut(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_DESCRIPTION) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or(text)),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests;
