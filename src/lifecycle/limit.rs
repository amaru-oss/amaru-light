//! Usage limits of the accounts the agents run on.
//!
//! A limit belongs to the login, whichever runtimes, profiles and tickets
//! share it: the first turn that hits it records it for all of them. It is
//! kept in the database, so that a restart waits for the reset too. Until
//! then no turn starts on that login (`Job::run_agent`), and the scheduler
//! leaves the tickets alone whose next step needs it. Waiting is neither an
//! error nor a review round.

use super::{Job, Resolved, Services, graph, turn::Session};
use crate::{agent::Limit, db::UsageLimit, settings::ProjectSettings, ticket::Ticket};
use anyhow::Result;
use chrono::{Duration, Utc};
use serde_json::json;
use std::fmt;

/// How long to wait for a limit that does not say when it resets, before
/// a turn finds out whether it did.
const UNKNOWN_WAIT: Duration = Duration::minutes(30);

/// A turn did not run, or did not finish, because its account has no usage
/// left. Not the ticket's fault: the scheduler starts the ticket again after
/// the reset.
#[derive(Debug)]
pub struct UsageLimited {
    pub limit: UsageLimit,
    /// The session the turn worked in before it hit the limit, if it got to
    /// do anything.
    pub session: Option<String>,
}

impl fmt::Display for UsageLimited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let UsageLimit {
            name,
            until,
            message,
            ..
        } = &self.limit;
        let until = until.format("%Y-%m-%d %H:%M UTC");
        write!(
            f,
            "{name} hit its usage limit; work goes on at {until}: {message}"
        )
    }
}

impl std::error::Error for UsageLimited {}

impl Services {
    /// The usage limit that holds now for the login `resolved` runs with.
    pub fn limit_on(&self, resolved: &Resolved) -> Result<Option<UsageLimit>> {
        let limit = self.store.usage_limit(&resolved.login())?;
        Ok(limit.filter(UsageLimit::holds))
    }

    /// Record a limit a turn hit. One that holds longer stays: a weekly
    /// limit is not over with the 5-hour one.
    pub fn record_limit(&self, resolved: &Resolved, hit: &Limit) -> Result<UsageLimit> {
        let now = Utc::now();
        let limit = UsageLimit {
            account: resolved.login(),
            name: self.account_name(&resolved.account)?,
            message: hit.message.clone(),
            hit_at: now,
            resets_at: hit.resets_at,
            until: hit.resets_at.unwrap_or(now + UNKNOWN_WAIT),
        };
        if let Some(kept) = self.limit_on(resolved)?.filter(|k| k.until > limit.until) {
            return Ok(kept);
        }
        self.store.save_usage_limit(&limit)?;
        crate::scheduler::log(&format!(
            "{} hit its usage limit: no turn starts on it before {}",
            limit.name,
            limit.until.format("%Y-%m-%d %H:%M UTC")
        ));
        Ok(limit)
    }

    /// The limits that hold for the agents `names`, each once.
    pub fn limits_of(&self, names: &[String]) -> Result<Vec<UsageLimit>> {
        let mut found: Vec<UsageLimit> = Vec::new();
        if !self.any_limit()? {
            return Ok(found);
        }
        for name in names {
            // One that is not defined any more fails its own turn, which
            // says why.
            let Ok(resolved) = self.resolve(name) else {
                continue;
            };
            let limit = self.limit_on(&resolved)?;
            found.extend(limit.filter(|l| found.iter().all(|f| f.account != l.account)));
        }
        Ok(found)
    }

    /// The limits that hold for the agents that work or review on `project`.
    pub fn project_limits(&self, project: &ProjectSettings) -> Result<Vec<UsageLimit>> {
        let mut names = self.project_agents(project)?;
        if project.pr_review.enabled {
            names.extend(self.new_reviewers(project)?);
        }
        self.limits_of(&names)
    }

    /// The limit `ticket` waits for: the first to end, when none of the
    /// agents its next step could start with has usage left. A step that
    /// needs no agent, such as the checks or a push, waits for none.
    pub fn waits_for_limit(
        &self,
        project: &ProjectSettings,
        ticket: &Ticket,
    ) -> Result<Option<UsageLimit>> {
        if !ticket.state.needs_slot() || !self.any_limit()? {
            return Ok(None);
        }
        let mut first: Option<UsageLimit> = None;
        for agent in graph::next_agents(self, project, ticket)? {
            let own = ticket.session_agent.as_deref() == Some(agent.as_str());
            let pin = ticket.session_pin.as_deref().filter(|_| own);
            let Ok(resolved) = self.resolve_pinned(&agent, pin) else {
                return Ok(None);
            };
            let Some(limit) = self.limit_on(&resolved)? else {
                return Ok(None);
            };
            if first.as_ref().is_none_or(|f| limit.until < f.until) {
                first = Some(limit);
            }
        }
        Ok(first)
    }

    /// Whether any limit holds: asked first, as most of the time none does.
    fn any_limit(&self) -> Result<bool> {
        Ok(self.store.usage_limits()?.iter().any(UsageLimit::holds))
    }
}

impl Job<'_> {
    /// Refuse a turn on a login that has no usage left.
    pub(super) fn within_limit(&self, agent: &str, resolved: &Resolved) -> Result<()> {
        let Some(limit) = self.svc.limit_on(resolved)? else {
            return Ok(());
        };
        self.limited(agent, limit, None, false)
    }

    /// The error of a turn that hit `hit`, recorded for every ticket on the
    /// same login.
    pub(super) fn hit_limit(
        &self,
        agent: &str,
        resolved: &Resolved,
        hit: &Limit,
        session: Option<String>,
    ) -> Result<()> {
        let limit = self.svc.record_limit(resolved, hit)?;
        self.limited(agent, limit, session, true)
    }

    fn limited(
        &self,
        agent: &str,
        limit: UsageLimit,
        session: Option<String>,
        started: bool,
    ) -> Result<()> {
        self.event(
            "AGENT_LIMITED",
            &json!({ "agent": agent, "account": limit.name, "resets_at": limit.resets_at,
                     "until": limit.until, "message": limit.message, "started": started }),
        )?;
        Err(UsageLimited { limit, session }.into())
    }

    /// Keep what a turn that hit a limit leaves behind. The session it
    /// worked in is the one to resume; one it only opened is not. Without a
    /// session to resume, the guidance in the turn's prompt is lost with it,
    /// and waits for the next turn instead.
    pub(super) fn keep_after_limit(
        &mut self,
        agent: &str,
        mode: Session,
        limited: &UsageLimited,
    ) -> Result<()> {
        if mode == Session::Ticket
            && let Some(session) = &limited.session
        {
            return self.keep_session(agent, session);
        }
        let ids = std::mem::take(&mut self.delivered);
        if ids.is_empty() {
            return Ok(());
        }
        self.svc.store.take_back_guidance(&ids)?;
        self.event("GUIDANCE_TAKEN_BACK", &json!({ "ids": ids }))
    }
}
