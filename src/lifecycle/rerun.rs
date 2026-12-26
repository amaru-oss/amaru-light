//! A second try for failed CI jobs before the agent looks at them.
//!
//! A job often fails for a reason that is not in the change, such as a
//! download that timed out. Like a failed local check, it runs once more
//! before a turn is spent on it. The forge counts the attempts of a run, so a
//! run that anybody already repeated is not repeated again.

use super::Services;
use crate::{
    forge::{CiRun, CiStatus, Feedback, FeedbackKind, Refused},
    ticket::Ticket,
};
use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use std::collections::BTreeSet;

/// How long a run that was asked to start again may still show its first
/// attempt, or the request may stay without an answer, before the ticket stops
/// waiting for the second one.
const START_WITHIN: Duration = Duration::minutes(10);

/// What to do about one failed run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// The agent should look at it.
    Fix,
    /// Its result is not final yet.
    Wait,
    Rerun,
}

/// `asked` is when the daemon asked for the second attempt, if it did.
fn next(run: CiRun, asked: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Next {
    match (run.status, run.attempt, asked) {
        (CiStatus::Running, ..) => Next::Wait,
        (CiStatus::Completed, 1, None) => Next::Rerun,
        // GitHub may have accepted the re-run and not show it yet.
        (CiStatus::Completed, 1, Some(at)) if now - at < START_WITHIN => Next::Wait,
        _ => Next::Fix,
    }
}

/// The CI runs behind the feedback, when it is nothing but failed jobs that
/// can run again. Anything else, a person's review above all, is acted on at
/// once.
fn failed_runs(feedback: &[Feedback]) -> Option<BTreeSet<u64>> {
    feedback
        .iter()
        .map(|f| f.ci_run.filter(|_| f.kind == FeedbackKind::FailedCheck))
        .collect()
}

/// Whether the failed CI jobs in `feedback` get another try before the agent
/// acts on them: the ticket then keeps waiting for the review, and a later
/// poll sees how they ended. Runs that are over get their failed jobs started
/// again, each once. One read per failed run and poll, and one write per run.
pub(super) async fn awaited(
    svc: &Services,
    ticket: &Ticket,
    commit: &str,
    feedback: &[Feedback],
) -> Result<bool> {
    let Some(runs) = failed_runs(feedback) else {
        return Ok(false);
    };
    if svc.below_write(&ticket.repo).await {
        let why = format!("the account may not write to {}", ticket.repo);
        report_skipped(svc, ticket, &why)?;
        return Ok(false);
    }
    match second_try(svc, ticket, commit, &runs).await {
        Err(e) if refused(&e) => {
            report_skipped(svc, ticket, &format!("{e:#}"))?;
            Ok(false)
        }
        // Anything else says nothing about the runs: the next poll asks again.
        result => result,
    }
}

async fn second_try(
    svc: &Services,
    ticket: &Ticket,
    commit: &str,
    runs: &BTreeSet<u64>,
) -> Result<bool> {
    let mut again = Vec::new();
    for &run in runs {
        let found = svc.forge.ci_run(&ticket.repo, run).await?;
        match next(found, asked(svc, ticket, run)?, Utc::now()) {
            Next::Fix => return Ok(false),
            Next::Wait => {}
            Next::Rerun => again.push(run),
        }
    }
    for run in again {
        // Recorded before the call: when no answer comes, however often it is
        // made, `START_WITHIN` ends the wait.
        let payload = json!({ "commit": commit, "run": run });
        svc.store.event(ticket.id, "CI_RERUN", &payload)?;
        crate::scheduler::log(&format!(
            "{}: CI run {run} failed: starting its failed jobs again",
            ticket.reference()
        ));
        svc.forge.rerun_failed_jobs(&ticket.repo, run).await?;
    }
    Ok(true)
}

/// When the daemon started the failed jobs of `run` again, if it did.
fn asked(svc: &Services, ticket: &Ticket, run: u64) -> Result<Option<DateTime<Utc>>> {
    let events = svc.store.events_of_kind(ticket.id, "CI_RERUN")?;
    let Some(event) = events.iter().rfind(|e| e.payload["run"] == run) else {
        return Ok(None);
    };
    let at = DateTime::parse_from_rfc3339(&event.at)
        .with_context(|| format!("event {} has no valid time", event.id))?;
    Ok(Some(at.to_utc()))
}

/// Whether the forge will not repeat the run however often it is asked: the
/// token lacks the permission, or the run is too old or gone. A rate limit,
/// which GitHub also answers with 403, passes.
fn refused(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Refused>().is_some_and(|r| {
        matches!(r.status, 403 | 404 | 410 | 422)
            && !r.message.to_lowercase().contains("rate limit")
    })
}

/// Say once per ticket that failed CI goes to the agent without a second try.
fn report_skipped(svc: &Services, ticket: &Ticket, why: &str) -> Result<()> {
    let said = svc.store.events_of_kind(ticket.id, "CI_RERUN_SKIPPED")?;
    if !said.is_empty() {
        return Ok(());
    }
    crate::scheduler::log(&format!(
        "{}: cannot start failed CI jobs again: {why}",
        ticket.reference()
    ));
    let payload = json!({ "error": why });
    svc.store.event(ticket.id, "CI_RERUN_SKIPPED", &payload)?;
    Ok(())
}

#[cfg(test)]
mod tests;
