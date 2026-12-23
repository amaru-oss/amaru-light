//! Where the new run of a retried or reopened ticket starts.

use super::{mirror, run_graph};
use crate::{
    db::RunQuery,
    lifecycle::Job,
    ticket::State,
    workflow::{
        entry::{before, can_start_at, leads_to},
        model::{Graph, Node, NodeKind, SystemAction},
        plan::StepStatus,
        records::Run,
    },
};
use anyhow::Result;

/// What the runs before the new one did.
#[derive(Default)]
struct Past {
    steps: Vec<PastStep>,
    /// The graphs of their workflow versions.
    graphs: Vec<Graph>,
}

struct PastStep {
    node: String,
    action: Option<SystemAction>,
    done: bool,
}

/// The action of a system step; none for any other step.
fn action(graph: &Graph, id: &str) -> Option<SystemAction> {
    match graph.node(id).map(|n| &n.kind) {
        Some(NodeKind::System(s)) => Some(s.action),
        _ => None,
    }
}

/// Whether a ticket in `state` can be at a step with this action. A self review
/// or publish step that owes a check run shows the checks meanwhile.
fn shows(action: SystemAction, state: State, rechecks: bool) -> bool {
    let checks_first = matches!(action, SystemAction::SelfReview | SystemAction::Publish);
    action != SystemAction::Implement
        && (mirror(action) == state || (rechecks && checks_first && state == State::Checking))
}

impl Past {
    /// The step of `graph` that does what a ticket in `state` has to do next,
    /// when the earlier runs came that far. None starts the workflow from its
    /// first step: a ticket that is being implemented needs what the steps
    /// before it report.
    fn entry<'g>(&self, graph: &'g Graph, state: State, rechecks: bool) -> Option<&'g str> {
        let came = self
            .steps
            .iter()
            .rfind(|s| s.action.is_some_and(|a| shows(a, state, rechecks)));
        let (id, came) = match came {
            Some(step) => (graph.node(&step.node)?.id.as_str(), true),
            None => (self.first_review(graph, state)?, false),
        };
        let same = action(graph, id).is_some_and(|a| shows(a, state, rechecks));
        (same && self.passed_what_is_before(graph, id, came) && can_start_at(graph, id))
            .then_some(id)
    }

    /// The step that addresses a review, for a ticket whose run waited for one
    /// and never got any feedback.
    fn first_review<'g>(&self, graph: &'g Graph, state: State) -> Option<&'g str> {
        let waited = self
            .steps
            .iter()
            .any(|s| s.action == Some(SystemAction::AwaitReview));
        if state != State::AddressingReview || !waited {
            return None;
        }
        let mut addresses = graph
            .nodes
            .iter()
            .map(|n| n.id.as_str())
            .filter(|id| action(graph, id) == Some(SystemAction::AddressReview));
        match (addresses.next(), addresses.next()) {
            (Some(only), None) => Some(only),
            _ => None,
        }
    }

    /// Whether starting at `id` leaves out no approval or form that nobody
    /// answered, and no step that a changed graph puts before it. A run that
    /// `came` to `id` in this same graph took a way there that needed no other
    /// answer. One that a review round asks for again counts only when the run
    /// stopped right at `id`.
    fn passed_what_is_before(&self, graph: &Graph, id: &str, came: bool) -> bool {
        let same = self.graphs.iter().all(|old| old == graph);
        if same && self.steps.last().is_some_and(|s| s.node == id) {
            return true;
        }
        let ran = |n: &Node| self.steps.iter().any(|s| s.done && s.node == n.id);
        before(graph, id)
            .into_iter()
            .filter(|n| !n.kind.is_instant())
            .all(|n| match n.kind {
                NodeKind::Human(_) => !leads_to(graph, id, &n.id) && ((same && came) || ran(n)),
                _ => same || ran(n),
            })
    }
}

impl Job<'_> {
    /// The graph of an earlier run, or none when this build cannot read it:
    /// after a downgrade, a version may have a step this build does not know.
    /// Trying again would not help then, so the caller starts over. Any other
    /// error goes to the scheduler, which tries again.
    pub(super) fn readable_graph(&self, run: &Run) -> Result<Option<Graph>> {
        match run_graph(self.svc, run) {
            Ok(graph) => Ok(Some(graph)),
            Err(e)
                if e.chain()
                    .any(|c| c.downcast_ref::<serde_json::Error>().is_some()) =>
            {
                self.log(&format!(
                    "cannot read the workflow of run {}, so its work starts over: {e:#}",
                    run.id
                ));
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// What the ticket's run `last` did, with the runs before it that it went
    /// on from. Nothing when this build cannot read one of them.
    fn past(&self, last: &Run) -> Result<Past> {
        let query = RunQuery {
            ticket: Some(self.ticket.id),
            workflow: Some(last.workflow_id.clone()),
            limit: 20,
            ..RunQuery::default()
        };
        let mut past = Past::default();
        for run in self.svc.store.runs(&query)?.0 {
            let Some(graph) = self.readable_graph(&run)? else {
                return Ok(Past::default());
            };
            let steps = self.svc.store.steps(run.id)?;
            let midway = steps.first().is_some_and(|s| s.node != graph.start);
            let steps = steps.into_iter().map(|s| PastStep {
                action: action(&graph, &s.node),
                done: s.status == StepStatus::Done,
                node: s.node,
            });
            past.steps.splice(0..0, steps);
            past.graphs.push(graph);
            if !midway {
                break;
            }
        }
        Ok(past)
    }

    /// Start a new run of the workflow whose run `last` ended without success,
    /// at the step that matches the ticket's state.
    pub(super) fn run_again(&mut self, last: &Run) -> Result<Run> {
        let past = self.past(last)?;
        let (state, rechecks) = (self.ticket.state, self.ticket.recheck.is_due());
        let at = |graph: &Graph| past.entry(graph, state, rechecks).map(str::to_owned);
        let (run, picked) = self.start_run_at(&last.workflow_id, &at)?;
        // The run goes on with the same work: what it left out still counts.
        if picked && self.ticket.partial_in == Some(last.id) {
            self.ticket.partial_in = Some(run.id);
            self.save()?;
        }
        Ok(run)
    }
}
