//! Escalation (#31): when the implementation fails at an effort level — the fix
//! rounds run out, or the agent is challenged to exhaustion — redo the
//! implementation at the next level in a fresh session, before the second
//! opinion.
//!
//! The level only ever goes up, at most once per level, and never past the
//! project's ceiling. The stronger agent starts from the branch as it is and a
//! handover note of what was tried, kept in `.amaru/handover.md` (out of the
//! branch, like the plan), which only the first turn of that session reads. A
//! ticket whose agent a person chose, a workflow step
//! with an explicit agent, a terminal ticket, or a level a person set are never
//! escalated: the choice wins.

use super::{Job, guide::directions};
use crate::{
    checks::Failure,
    db::AgentScope,
    settings::Level,
    ticket::{EffortSource, State},
};
use anyhow::Result;
use serde_json::json;

/// The level above `from`, within the project's ceiling, or `None` when `from`
/// is already at the top of the configured range.
const fn next_level(from: Level, max: Level) -> Option<Level> {
    let next = match from {
        Level::Lite => Level::Balanced,
        Level::Balanced => Level::Max,
        Level::Max => return None,
    };
    // `Level` is ordered `Lite < Balanced < Max`; stay within the ceiling.
    if (next as u8) <= (max as u8) {
        Some(next)
    } else {
        None
    }
}

impl Job<'_> {
    /// Move the ticket up an effort level and redo the implementation from a
    /// fresh session. Returns the state to resume at when it escalates, or
    /// `None` when escalation does not apply and the caller goes on as today.
    ///
    /// `failure` is the failing check the guard has already passed, for the
    /// handover note; `None` when there is none, or it was not screened.
    ///
    /// A workflow step with an explicit `agent` must not reach here: its caller
    /// escalates only for a step whose agent follows the level.
    pub(super) async fn escalate(
        &mut self,
        signal: &str,
        failure: Option<&Failure>,
    ) -> Result<Option<State>> {
        let Some((from, to)) = self.escalation_target()? else {
            return Ok(None);
        };
        let reason = format!("escalated: {signal} at {from}");
        // `raise_effort` refuses to touch a person's level; that keeps a
        // person's choice final here too.
        if !self
            .ticket
            .raise_effort(to, EffortSource::Escalated, false, vec![reason.clone()])
        {
            return Ok(None);
        }
        if let Some(effort) = self.ticket.effort.as_mut() {
            effort.escalations.push(from);
        }
        self.start_fresh_session();
        self.write_handover(signal, &reason, failure)?;
        // Save before the next turn, so a daemon restarted right after this
        // resumes at the new level and does not escalate twice.
        self.save()?;
        self.event(
            "EFFORT_ESCALATED",
            &json!({ "from": from, "to": to, "signal": signal, "reason": reason }),
        )?;
        self.log(&format!("escalating from {from} to {to}: {signal}"));
        // Resume where the signal fired: the fix loop keeps the failing check's
        // context, an implement turn starts the stronger agent afresh otherwise.
        Ok(Some(if self.ticket.state == State::Checking {
            State::Checking
        } else {
            State::Implementing
        }))
    }

    /// Clear the session so the next turn starts afresh with the stronger
    /// agent — a session cannot change its model or runtime — and reset the fix
    /// budget and the second opinion. The branch and its commits are kept.
    fn start_fresh_session(&mut self) {
        self.ticket.session_id = None;
        self.ticket.session_agent = None;
        self.ticket.session_pin = None;
        self.ticket.fix_rounds = 0;
        self.ticket.second_opinion = None;
    }

    /// The levels to escalate from and to, or `None` when escalation does not
    /// apply: it is off, the ticket is terminal, a person chose its agent, the
    /// level was already left once, or there is no higher level in reach.
    fn escalation_target(&self) -> Result<Option<(Level, Level)>> {
        if !self.project.effort.escalate || self.ticket.state.is_terminal() {
            return Ok(None);
        }
        // A person who chose the ticket's agent keeps it: the choice wins over
        // the level, so the ticket does not escalate onto another agent.
        let chosen = self
            .svc
            .store
            .chosen_agent(&AgentScope::Ticket(self.ticket.id))?;
        if let Some(agent) = chosen
            && self.svc.knows_agent(&agent)?
        {
            return Ok(None);
        }
        let from = self.ticket.effort_level(self.project);
        // At most once per level, so a hopeless ticket does not run every model.
        if self
            .ticket
            .effort
            .as_deref()
            .is_some_and(|e| e.escalations.contains(&from))
        {
            return Ok(None);
        }
        Ok(next_level(from, self.project.effort.max).map(|to| (from, to)))
    }

    /// Write the handover note the stronger agent reads: why it was escalated,
    /// what the earlier attempt reported and decided, the check that kept
    /// failing, the operator's directions, and the plan if there is one. Kept
    /// in `.amaru/handover.md`, outside the branch like the plan, so it never
    /// ships. The caller passes only a failure the guard has already passed.
    fn write_handover(&self, signal: &str, reason: &str, failure: Option<&Failure>) -> Result<()> {
        let dir = self.worktree()?.join(".amaru");
        std::fs::create_dir_all(&dir)?;
        let note = format!(
            "# Handover to a stronger agent\n\nThe implementation at a lower effort level did not \
             succeed ({signal}). Amaru raised the level and started this fresh session. The branch \
             is kept as it is, with its commits: build on it, or reset it, as you judge best.\n\n\
             ## Why it was escalated\n\n- {reason}\n{}",
            self.attempt_details(failure)?
        );
        std::fs::write(dir.join("handover.md"), note)?;
        Ok(())
    }

    /// What the earlier attempt reported and decided, the check that kept
    /// failing, the operator's directions, and the plan if there is one, for
    /// the handover note.
    fn attempt_details(&self, failure: Option<&Failure>) -> Result<String> {
        let mut note = String::new();
        let summary = self.ticket.summary.as_deref().unwrap_or_default().trim();
        if !summary.is_empty() {
            note.push_str(&format!(
                "\n## What the earlier attempt reported\n\n{summary}\n"
            ));
        }
        if !self.ticket.assumptions.is_empty() {
            let items: String = self
                .ticket
                .assumptions
                .iter()
                .map(|a| format!("- {}\n", a.trim()))
                .collect();
            note.push_str(&format!("\n## Decisions it made\n\n{items}"));
        }
        if let Some(f) = failure {
            let output = f.output.trim();
            note.push_str(&format!(
                "\n## The check that kept failing\n\n`{}`:\n\n```\n{output}\n```\n",
                f.command
            ));
        }
        note.push_str(&self.directions_given()?);
        let plan = self.read_plan();
        if !plan.trim().is_empty() {
            note.push_str(&format!("\n## The plan\n\n{}\n", plan.trim()));
        }
        Ok(note)
    }

    /// The guidance the earlier sessions were given: it went into their
    /// prompts only, so the fresh session would not know it otherwise. Text a
    /// person gave directly, which the guard does not screen.
    fn directions_given(&self) -> Result<String> {
        let given = self.svc.store.delivered_guidance(self.ticket.id)?;
        if given.is_empty() {
            return Ok(String::new());
        }
        Ok(format!(
            "\n## Directions from the person who runs Amaru\n\nThey were given to the earlier \
             attempt, and still take precedence:\n\n{}\n",
            directions(&given)
        ))
    }

    /// The `## Earlier attempt` section for an implement, fix or step prompt
    /// after an escalation: only for the first turn of the fresh session, the
    /// one without a session yet, as later turns already have it. Empty
    /// otherwise, or when there is no handover note. Distinct from
    /// `plan::handover_section` (the plan-handover instruction, #29).
    pub(super) fn escalation_handover(&self) -> Result<String> {
        if self.ticket.session_id.is_some() {
            return Ok(String::new());
        }
        let path = self.worktree()?.join(".amaru/handover.md");
        let note = match std::fs::read_to_string(&path) {
            Ok(note) => note,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                // The note helps the agent but is not needed to go on.
                self.log(&format!("cannot read {}: {e}", path.display()));
                String::new()
            }
        };
        if note.trim().is_empty() {
            return Ok(String::new());
        }
        Ok(format!(
            "\n## Earlier attempt (handover)\n\n{}\n\nRead this before you start; it is kept in \
             `.amaru/handover.md`.\n",
            note.trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::next_level;
    use crate::settings::Level;

    #[test]
    fn next_level_climbs_within_the_ceiling() {
        assert_eq!(next_level(Level::Lite, Level::Max), Some(Level::Balanced));
        assert_eq!(next_level(Level::Balanced, Level::Max), Some(Level::Max));
        assert_eq!(next_level(Level::Max, Level::Max), None);
        // The ceiling stops the climb.
        assert_eq!(
            next_level(Level::Lite, Level::Balanced),
            Some(Level::Balanced)
        );
        assert_eq!(next_level(Level::Balanced, Level::Balanced), None);
        assert_eq!(next_level(Level::Lite, Level::Lite), None);
    }
}
