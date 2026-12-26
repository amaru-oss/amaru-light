//! What the review steps of one round did, read back from the events of the
//! workflow run.

use super::{DIRECTED, POSTED, READY, WRITTEN};
use crate::{
    db::Event,
    forge::{LineNote, Verdict},
    workflow::records::StepRun,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// What one reviewer wrote about one commit.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Written {
    /// The agent's key, and how people know it.
    pub agent: String,
    pub name: String,
    pub head: String,
    pub verdict: Verdict,
    pub summary: String,
    pub text: String,
    /// What it says about lines of the diff, which `text` leaves out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<LineNote>,
}

impl Written {
    /// All it wrote, as one text.
    pub fn whole(&self) -> String {
        super::lines::listed(&self.text, &self.comments)
    }
}

/// Whose texts a review step adds to the round's review, in this order: a
/// reviewer that was taken out while the step was stopped has no say in it.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Ready {
    pub head: String,
    pub agents: Vec<String>,
}

/// One time the run comes to a step, whatever the number of attempts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Visit {
    node: String,
    visit: u32,
}

impl Visit {
    pub fn of(step: &StepRun) -> Self {
        Self {
            node: step.node.clone(),
            visit: step.visit,
        }
    }
}

/// What a review step did in this round.
#[derive(Debug)]
struct Part {
    by: Visit,
    /// Each reviewer's latest.
    written: Vec<Written>,
    /// None while a reviewer still has to finish.
    ready: Option<Ready>,
}

/// What happened in this round so far.
#[derive(Debug, Default)]
pub(super) struct Round {
    /// What the review steps did, in order.
    parts: Vec<Part>,
    /// What steps wrote before they started over, oldest first: the workflow
    /// went back to them or to one before them, or a person gave directions.
    dropped: Vec<Part>,
    /// What people told the reviewers, oldest first.
    directions: Vec<String>,
}

impl Round {
    /// Forget what the step `by` did on an earlier visit, and what the steps
    /// after it did: the workflow went back to it.
    pub fn go_back_to(&mut self, by: &Visit) {
        let earlier = |p: &Part| p.by.node == by.node && p.by != *by;
        if let Some(at) = self.parts.iter().position(earlier) {
            self.dropped.extend(self.parts.drain(at..));
        }
    }

    fn part(&mut self, by: &Visit) -> Option<&mut Part> {
        self.go_back_to(by);
        if !self.parts.iter().any(|p| p.by == *by) {
            self.parts.push(Part {
                by: by.clone(),
                written: Vec::new(),
                ready: None,
            });
        }
        self.parts.iter_mut().find(|p| p.by == *by)
    }

    /// Take in an event of the run that the step `by` recorded.
    pub fn add(&mut self, by: &Visit, event: Event) -> Result<()> {
        match event.kind.as_str() {
            POSTED => *self = Self::default(),
            DIRECTED => {
                let own = self.parts.extract_if(.., |p| p.by == *by);
                self.dropped.extend(own);
                let text = event.payload["text"].as_str();
                self.directions.extend(text.map(str::to_owned));
            }
            WRITTEN => {
                let new: Written = serde_json::from_value(event.payload)?;
                if let Some(part) = self.part(by) {
                    part.written.retain(|w| w.agent != new.agent);
                    part.written.push(new);
                }
            }
            READY => {
                let ready = serde_json::from_value(event.payload)?;
                if let Some(part) = self.part(by) {
                    part.ready = Some(ready);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// What `by` wrote before it was stopped.
    pub fn written_by(&self, by: &Visit) -> &[Written] {
        let part = self.parts.iter().find(|p| p.by == *by);
        part.map_or(&[], |p| &p.written)
    }

    /// What `agent` last wrote for the step of `by` before that started over,
    /// which was not posted.
    pub fn dropped(&self, by: &Visit, agent: &str) -> Option<&Written> {
        let mut earlier = self.dropped.iter().rev().filter(|p| p.by.node == by.node);
        earlier.find_map(|p| p.written.iter().find(|w| w.agent == agent))
    }

    /// What people told the reviewers in this round.
    pub fn directions(&self) -> &[String] {
        &self.directions
    }

    /// The commit the steps other than `by` reviewed. One review is about one
    /// commit, so `by` reads the same.
    pub fn head_before(&self, by: &Visit) -> Option<&str> {
        let mut others = self.parts.iter().filter(|p| p.by != *by);
        others.find_map(|p| p.ready.as_ref().map(|r| r.head.as_str()))
    }

    /// The commit this round's review is about and what goes into it; `None`
    /// before a step has all its reviewers done.
    pub fn ready(&self) -> Option<(String, Vec<Written>)> {
        let mut head = None;
        let mut all = Vec::new();
        for part in &self.parts {
            let Some(ready) = &part.ready else { continue };
            head.get_or_insert_with(|| ready.head.clone());
            let of = |agent: &String| part.written.iter().find(|w| w.agent == *agent).cloned();
            all.extend(ready.agents.iter().filter_map(of));
        }
        head.map(|head| (head, all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn visit(node: &str, visit: u32) -> Visit {
        let node = node.into();
        Visit { node, visit }
    }

    fn record(round: &mut Round, by: &Visit, kind: &str, payload: Value) {
        let event = Event {
            id: 0,
            at: String::new(),
            kind: kind.into(),
            payload,
            run_id: None,
            step_id: None,
        };
        round.add(by, event).unwrap();
    }

    /// `by` has its one reviewer, `agent`, read `head`.
    fn review(round: &mut Round, by: &Visit, agent: &str, head: &str) {
        let written = json!({ "agent": agent, "name": agent, "head": head,
            "verdict": "comment", "summary": "", "text": format!("{} {}", by.node, by.visit) });
        record(round, by, WRITTEN, written);
        record(round, by, READY, json!({ "head": head, "agents": [agent] }));
    }

    fn texts(round: &Round) -> Vec<String> {
        let (_, written) = round.ready().unwrap();
        written.into_iter().map(|w| w.text).collect()
    }

    #[test]
    fn a_review_has_what_every_step_of_the_round_wrote() {
        let (design, docs) = (visit("design", 1), visit("docs", 1));
        let mut round = Round::default();
        assert!(round.ready().is_none());
        review(&mut round, &design, "claude", "aaa");
        assert_eq!(round.head_before(&docs), Some("aaa"));
        assert_eq!(round.head_before(&design), None);
        // The same agent may review in both.
        review(&mut round, &docs, "claude", "aaa");
        assert_eq!(texts(&round), ["design 1", "docs 1"]);
        record(&mut round, &visit("post", 1), POSTED, json!({}));
        assert!(round.ready().is_none());
        assert_eq!(round.head_before(&docs), None);
    }

    #[test]
    fn a_step_the_workflow_goes_back_to_starts_over_with_those_after_it() {
        let mut round = Round::default();
        for node in ["design", "docs", "tests"] {
            review(&mut round, &visit(node, 1), "claude", "aaa");
        }
        let again = visit("docs", 2);
        round.go_back_to(&again);
        assert!(round.written_by(&again).is_empty());
        assert_eq!(round.head_before(&again), Some("aaa"));
        let before = round.dropped(&again, "claude").unwrap();
        assert_eq!(before.text, "docs 1");
        assert_eq!(round.dropped(&again, "codex"), None);
        review(&mut round, &again, "claude", "aaa");
        assert_eq!(texts(&round), ["design 1", "docs 2"]);
        round.go_back_to(&visit("design", 2));
        // Its latest, also when the workflow went back further.
        let before = round.dropped(&visit("docs", 3), "claude").unwrap();
        assert_eq!(before.text, "docs 2");
        assert_eq!(round.head_before(&visit("design", 2)), None);
    }

    #[test]
    fn directions_start_only_their_own_step_over() {
        let (design, docs) = (visit("design", 1), visit("docs", 1));
        let mut round = Round::default();
        review(&mut round, &design, "claude", "aaa");
        review(&mut round, &docs, "claude", "aaa");
        record(&mut round, &docs, DIRECTED, json!({ "text": "Be brief" }));
        assert!(round.written_by(&docs).is_empty());
        assert_eq!(texts(&round), ["design 1"]);
        assert_eq!(round.directions(), ["Be brief"]);
        // What it wrote is what the directions are about, not an older visit.
        let before = |round: &Round| round.dropped(&visit("docs", 2), "claude").cloned();
        assert_eq!(before(&round).unwrap().text, "docs 1");
        review(&mut round, &visit("docs", 2), "claude", "aaa");
        record(&mut round, &visit("docs", 2), DIRECTED, json!({}));
        assert_eq!(before(&round).unwrap().text, "docs 2");
        record(&mut round, &visit("post", 1), POSTED, json!({}));
        assert!(round.directions().is_empty(), "they were for that review");
    }
}
