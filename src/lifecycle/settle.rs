//! Judging the agent's report before acting on it. An agent that says it
//! is blocked must say why a person has to act; a reason the daemon or the
//! agent can handle itself (pushing, pull requests, rebases, conflicts,
//! checks) is challenged in the same session before the ticket stops.

use super::{Job, blocked, turn::Session};
use crate::{
    contract::{Blocker, Report, Status},
    ticket::{Goal, State},
};
use anyhow::Result;
use serde_json::json;

/// How many times a report that stops the ticket is sent back to the agent
/// before the daemon accepts it.
pub const MAX_CHALLENGES: u32 = 2;

/// The kinds of blocker that need a person.
pub const BLOCKER_KINDS: [&str; 4] = ["decision", "access", "external", "unsafe"];

/// Words that mark a reason as one the daemon or the agent handles: Amaru
/// pushes and publishes, the agent rebases and fixes, and checks that only
/// run after the push are run by Amaru.
const MECHANICAL: [&str; 16] = [
    "push",
    "pull request",
    "gh pr",
    "open a pr",
    "create a pr",
    "opening a pr",
    "rebase",
    "merge conflict",
    "conflicts with the base",
    "conflicts with main",
    "conflicts with master",
    "not published",
    "publish the branch",
    "only run in",
    "only runs in",
    "after the push",
];

/// Why a report that stops the ticket is not accepted, if it is not.
pub fn objection(report: &Report) -> Option<String> {
    if report.status == Status::Done {
        return None;
    }
    let blocker = report.blocker.as_ref();
    if report.status == Status::Blocked
        && let Some(why) = missing_blocker(blocker)
    {
        return Some(why);
    }
    let text = [
        report.summary.as_str(),
        report.question.as_deref().unwrap_or_default(),
        blocker.map_or("", |b| b.detail.as_str()),
    ]
    .join("\n")
    .to_lowercase();
    MECHANICAL.iter().find(|w| text.contains(*w)).map(|word| {
        format!(
            "its reason is about \"{word}\": that is handled by Amaru or by you, never a reason for a person to step in"
        )
    })
}

/// Why a "blocked" report's blocker does not say what a person must do.
fn missing_blocker(blocker: Option<&Blocker>) -> Option<String> {
    let Some(blocker) = blocker else {
        return Some(
            "it reports \"blocked\" without a \"blocker\" saying what a person must do".into(),
        );
    };
    let kind = blocker.kind.trim().to_lowercase();
    if BLOCKER_KINDS.contains(&kind.as_str()) {
        return None;
    }
    Some(format!(
        "\"{}\" is not a kind of blocker: it must be one of {}",
        blocker.kind,
        BLOCKER_KINDS.join(", ")
    ))
}

/// The reason the ticket stops with, for the person who has to act.
fn reason(report: &Report, challenges: u32) -> String {
    let mut text = match &report.blocker {
        Some(Blocker { kind, detail, .. }) if !detail.trim().is_empty() => {
            format!(
                "{} ({}): {}",
                report.summary.trim(),
                kind.trim(),
                detail.trim()
            )
        }
        _ => report.summary.trim().to_owned(),
    };
    let tried: Vec<String> = report
        .blocker
        .iter()
        .flat_map(|b| &b.tried)
        .map(|t| format!("- {}", t.trim()))
        .collect();
    if !tried.is_empty() {
        text.push_str(&format!("\n\nThe agent tried:\n{}", tried.join("\n")));
    }
    if challenges > 0 {
        text.push_str(&format!(
            "\n\nAmaru sent this back to the agent {challenges} time(s) before accepting it."
        ));
    }
    text
}

impl Job<'_> {
    /// Act on the agent's report: the next state, or the stop it asks for.
    pub(super) async fn accept(&mut self, report: Report, next: State) -> Result<State> {
        let (report, challenges) = self.settle(report).await?;
        self.conclude(report, next, challenges).await
    }

    /// Send a report that stops the ticket for a reason the agent or the
    /// daemon can handle back to the agent, up to `MAX_CHALLENGES` times.
    /// Returns the last report and how many times it was challenged.
    pub(super) async fn settle(&mut self, mut report: Report) -> Result<(Report, u32)> {
        if self.ticket.goal != Goal::Implement {
            return Ok((report, 0));
        }
        let mut challenges = 0;
        while challenges < MAX_CHALLENGES {
            let Some(why) = objection(&report) else {
                break;
            };
            challenges += 1;
            self.log(&format!("sending the agent's report back: {why}"));
            self.event(
                "REPORT_CHALLENGED",
                &json!({ "why": why, "status": format!("{:?}", report.status),
                         "summary": report.summary, "round": challenges }),
            )?;
            let prompt = self.svc.prompts.render("challenge", &[("why", &why)]);
            let agent = self.agent()?;
            report = self.turn(&agent, &prompt, Session::Ticket).await?;
        }
        Ok((report, challenges))
    }

    /// Record the report and turn its status into the next state.
    pub(super) async fn conclude(
        &mut self,
        report: Report,
        next: State,
        challenges: u32,
    ) -> Result<State> {
        self.ticket.summary = Some(report.summary.clone());
        self.ticket.complete = report.complete;
        for assumption in &report.assumptions {
            if !self.ticket.assumptions.contains(assumption) {
                self.ticket.assumptions.push(assumption.clone());
            }
        }
        self.save()?;
        match report.status {
            Status::Done => Ok(next),
            Status::Blocked => Err(blocked(reason(&report, challenges))),
            Status::NeedsClarification => {
                let question = report.question.clone().unwrap_or(report.summary);
                let body =
                    format!("Amaru needs clarification before it can continue:\n\n{question}");
                let (repo, number) = (self.ticket.repo.clone(), self.ticket.number);
                self.svc.source.comment(&repo, number, &body).await?;
                Err(blocked(format!("waiting for an answer: {question}")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(status: Status, summary: &str, blocker: Option<(&str, &str)>) -> Report {
        Report {
            status,
            summary: summary.into(),
            complete: false,
            assumptions: Vec::new(),
            files: Vec::new(),
            blocker: blocker.map(|(kind, detail)| Blocker {
                kind: kind.into(),
                detail: detail.into(),
                tried: Vec::new(),
            }),
            question: None,
            replies: Vec::new(),
        }
    }

    #[test]
    fn done_is_never_challenged() {
        let done = report(Status::Done, "Pushed nothing, Amaru will push", None);
        assert_eq!(objection(&done), None);
    }

    #[test]
    fn a_block_needs_a_known_kind_of_blocker() {
        let bare = report(Status::Blocked, "Cannot go on", None);
        assert!(objection(&bare).unwrap().contains("without a \"blocker\""));
        let odd = report(Status::Blocked, "Cannot go on", Some(("tired", "x")));
        assert!(objection(&odd).unwrap().contains("not a kind of blocker"));
        let real = report(
            Status::Blocked,
            "The issue asks for two incompatible APIs",
            Some(("decision", "Pick v1 or v2 of the endpoint")),
        );
        assert_eq!(objection(&real), None);
    }

    #[test]
    fn mechanical_reasons_are_challenged() {
        let push = report(
            Status::Blocked,
            "Amaru must publish the branch because pushing was explicitly prohibited.",
            Some(("access", "I may not push")),
        );
        assert!(objection(&push).unwrap().contains("push"));
        let conflict = report(
            Status::Blocked,
            "Stopped",
            Some(("external", "The branch has a merge conflict with main")),
        );
        assert!(objection(&conflict).is_some());
        let mut question = report(Status::NeedsClarification, "Unsure", None);
        question.question = Some("Should I open a PR for this?".into());
        assert!(objection(&question).is_some());
    }

    #[test]
    fn the_reason_names_the_kind_what_was_tried_and_the_challenges() {
        let mut r = report(
            Status::Blocked,
            "Needs a token",
            Some(("access", "Add SONAR_TOKEN to the environment")),
        );
        r.blocker.as_mut().unwrap().tried = vec!["Ran without it".into()];
        let text = reason(&r, 2);
        assert!(text.starts_with("Needs a token (access): Add SONAR_TOKEN"));
        assert!(text.contains("- Ran without it"));
        assert!(text.contains("2 time(s)"));
    }
}
