//! Where a run waits for people: human steps, essential questions, and
//! steps that stopped with no edge for their outcome. Also where a run
//! learns what happened to its pull request.

use super::{follow, run_graph, waiting_reviews};
use crate::{
    db::{Finish, Note},
    lifecycle::{Answer, BLOCKED_LABEL, Services, unblock},
    ticket::{State, Ticket},
    workflow::{
        model::{EdgeOn, Graph, HumanKind, NodeKind},
        plan::{self, Advance, NewStep, Outcome, OutcomeKind, RunStatus, StepStatus},
        records::{Intervention, InterventionKind, InterventionStatus, Run, StepRun},
    },
};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

/// Ask a person about a step that stopped with no edge for its outcome.
pub(super) fn suspend(
    svc: &Services,
    run: &Run,
    step: &plan::Step,
    outcome: &Outcome,
) -> Result<()> {
    let (kind, request) = if outcome.kind == OutcomeKind::NeedsInput {
        let questions: Vec<&str> = outcome
            .questions
            .iter()
            .filter(|q| q.essential)
            .map(|q| q.text.as_str())
            .collect();
        let request = json!({ "summary": outcome.summary, "questions": questions });
        (InterventionKind::Question, request)
    } else {
        let why = outcome
            .error
            .clone()
            .unwrap_or_else(|| outcome.summary.clone());
        (
            InterventionKind::Unblock,
            json!({ "summary": outcome.summary, "reason": why }),
        )
    };
    let id = svc
        .store
        .open_intervention(run.id, step.id, kind, &request)?;
    let payload = json!({ "id": id, "kind": kind, "node": step.node });
    svc.store.run_event(
        run.ticket_id,
        (run.id, Some(step.id)),
        "INTERVENTION_OPENED",
        &payload,
    )
}

/// Ask a person for every human step that waits without a request.
pub(super) fn open_for_new_steps(svc: &Services, run: &Run, graph: &Graph) -> Result<()> {
    let asked: Vec<i64> = svc
        .store
        .interventions(None, Some(run.id), false)?
        .iter()
        .map(|i| i.step_id)
        .collect();
    for step in svc.store.steps(run.id)? {
        let Some(NodeKind::Human(h)) = graph.node(&step.node).map(|n| &n.kind) else {
            continue;
        };
        if step.status != StepStatus::Waiting || asked.contains(&step.id) {
            continue;
        }
        let kind = match h.ask {
            HumanKind::Approval => InterventionKind::Approval,
            HumanKind::Input => InterventionKind::Input,
        };
        let request = json!({ "prompt": h.prompt, "fields": h.fields });
        let id = svc
            .store
            .open_intervention(run.id, step.id, kind, &request)?;
        let payload = json!({ "id": id, "kind": kind, "node": step.node });
        svc.store.run_event(
            run.ticket_id,
            (run.id, Some(step.id)),
            "INTERVENTION_OPENED",
            &payload,
        )?;
    }
    Ok(())
}

/// What the issue comment says when the run waits for a person.
pub(super) fn reason(i: &Intervention) -> String {
    let text = |key: &str| {
        i.request[key]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    match i.kind {
        InterventionKind::Approval => format!(
            "the workflow waits for an approval: {} Approve or reject it on the web page: \
             guidance, comments and unblocking do not answer it.",
            sentence(&text("prompt"))
        ),
        InterventionKind::Input if has_required(&i.request) => format!(
            "the workflow waits for input: {} Fill in the form on the web page: guidance, \
             comments and unblocking do not answer it.",
            sentence(&text("prompt"))
        ),
        InterventionKind::Input => format!("the workflow waits for input: {}", text("prompt")),
        InterventionKind::Question => {
            let questions: Vec<&str> = i.request["questions"]
                .as_array()
                .map(|q| q.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            format!("waiting for an answer: {}", questions.join(" "))
        }
        InterventionKind::Unblock => text("reason"),
    }
}

/// `text` ending as a sentence does, for another one to follow.
fn sentence(text: &str) -> String {
    if text.ends_with(['.', '?', '!']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

/// A person let the blocked ticket go on: its run goes on at once, as far as
/// unblocking answers what it waited for. For the save of the ticket
/// ([`crate::db::Store::save_with`]).
pub fn resume_run(svc: &Services, ticket: &Ticket) -> Result<()> {
    let Some(run) = svc.store.active_run(ticket.id)? else {
        return Ok(());
    };
    let open = svc.store.interventions(None, Some(run.id), true)?;
    resume(svc, &run, &run_graph(svc, &run)?, &open)
}

/// Settle the requests in `open`, as far as unblocking answers them. Guidance,
/// a reviewer's comment, `amaru unblock` and removing the label all unblock, so
/// none of them may answer a gate: an approval, or an input form with required
/// fields, waits for its answer on the web page.
pub(super) fn resume(
    svc: &Services,
    run: &Run,
    graph: &Graph,
    open: &[Intervention],
) -> Result<()> {
    for i in open.iter().filter(|i| !needs_page(i)) {
        let response = json!({ "approved": true, "resumed": true });
        if svc.store.answer_intervention(i.id, &response, "unblock")? {
            // Unblocking approves, so it never rejects.
            resolve(svc, run, graph, i, &response)?;
        }
    }
    let_run(svc, run)?;
    // Last, so that a human step the run reached while no job drove it (an
    // operator published the step before it) is asked, not answered.
    open_for_new_steps(svc, run, graph)
}

/// Let a suspended run go on. One that ended meanwhile stays ended.
fn let_run(svc: &Services, run: &Run) -> Result<()> {
    let now = svc.store.run(run.id)?;
    if now.is_some_and(|r| r.status == RunStatus::Suspended) {
        let status = RunStatus::Running;
        svc.store.set_run_status(run.id, status, None)?;
    }
    Ok(())
}

/// Only an answer on the web page (or its API) settles this request:
/// unblocking the ticket must not.
fn needs_page(i: &Intervention) -> bool {
    match i.kind {
        InterventionKind::Approval => true,
        InterventionKind::Input => has_required(&i.request),
        InterventionKind::Question | InterventionKind::Unblock => false,
    }
}

/// The request a blocked run names, and where a person answers: on the
/// web page only when none of the open requests resumes on unblock. When
/// one does, the reason names that one, so that the comment's "remove the
/// label to let it continue" fits it.
pub(super) fn blocking(open: &[Intervention]) -> Option<(&Intervention, Answer)> {
    match open.iter().find(|i| !needs_page(i)) {
        Some(i) => Some((i, Answer::Anywhere)),
        None => open.first().map(|i| (i, Answer::OnPage)),
    }
}

/// The request a ticket waits for when it is blocked only for requests
/// that need an answer on the web page: unblocking it would only block it
/// again. A run is suspended only while it waits for its requests: when
/// its job rests (`Job::rest`), or when an advance suspends it (`apply` in
/// `src/db/workflows.rs`), which always opens an Unblock or Question
/// request, neither of which needs the page. A ticket blocked for another
/// reason (an error, a step out of retries) while a parallel branch waits
/// for an approval has a run still running, and unblocking it is safe:
/// `resume` leaves the approval open.
pub fn waits_on_page(svc: &Services, ticket_id: i64) -> Result<Option<Intervention>> {
    let Some(run) = svc.store.active_run(ticket_id)? else {
        return Ok(None);
    };
    if run.status != RunStatus::Suspended {
        return Ok(None);
    }
    let open = svc.store.interventions(None, Some(run.id), true)?;
    if open.iter().all(needs_page) {
        return Ok(open.into_iter().next());
    }
    Ok(None)
}

/// Suspend the run of a request its ticket is blocked for. A run whose request
/// was answered or closed meanwhile went on, or ended: it stays as it is.
pub fn suspend_for(svc: &Services, request: &Intervention) -> Result<()> {
    let now = svc.store.intervention(request.id)?;
    if now.is_some_and(|i| i.status == InterventionStatus::Open) {
        let status = RunStatus::Suspended;
        svc.store.set_run_status(request.run_id, status, None)?;
    }
    Ok(())
}

fn has_required(request: &Value) -> bool {
    request["fields"]
        .as_array()
        .is_some_and(|f| f.iter().any(|f| f["required"].as_bool() == Some(true)))
}

/// Answer an intervention from the web page, then let the ticket go on. The
/// answer, what it does to the run and the ticket are saved together. A
/// rejection that ends the run keeps the ticket blocked instead, with the
/// rejection as its reason: a person said no, so the workflow must not start
/// over by itself.
pub async fn answer(svc: &Services, id: i64, response: &Value, by: &str) -> Result<()> {
    let settled = svc
        .store
        .together(|| settle_answer(svc, id, response, by))?;
    match settled {
        Settled::Unblocked(ticket) => {
            // The answer and the ticket are saved already: a label left behind
            // must not keep the ticket blocked.
            crate::lifecycle::try_unlabel(svc, &ticket, BLOCKED_LABEL).await;
        }
        // The ticket is saved as blocked already, with the reason on the page:
        // failing now would leave the answer recorded and report an error.
        Settled::Rejected { ticket, reason } => crate::scheduler::log_err(
            crate::lifecycle::say_blocked(svc, &ticket, &reason).await,
            &format!(
                "{}: cannot post the rejection on the issue",
                ticket.reference()
            ),
        ),
        Settled::Running => {}
    }
    Ok(())
}

/// What an answer left to do on the issue.
enum Settled {
    /// The blocked ticket goes on: its label goes.
    Unblocked(Box<Ticket>),
    /// The ticket stays blocked: the issue says why.
    Rejected { ticket: Box<Ticket>, reason: String },
    /// Nothing: the ticket belongs to its job, running or next.
    Running,
}

/// Record the answer, its run and its ticket. For [`crate::db::Store::together`].
fn settle_answer(svc: &Services, id: i64, response: &Value, by: &str) -> Result<Settled> {
    let i = svc
        .store
        .intervention(id)?
        .with_context(|| format!("no intervention {id}"))?;
    let run = svc.store.run(i.run_id)?.context("the run is gone")?;
    let graph = run_graph(svc, &run)?;
    check_answer(&graph, &i, response)?;
    if !svc.store.answer_intervention(id, response, by)? {
        bail!(crate::agents::InUse(
            "this request was already answered or closed".into()
        ));
    }
    match resolve(svc, &run, &graph, &i, response)? {
        // Any other request stays open: when the run has nothing else to do, the
        // ticket stops for it again.
        Resolved::Goes => unblock_answered(svc, run.ticket_id, by, |_| let_run(svc, &run)),
        Resolved::Rejected { reason } => {
            let comment = response["comment"].as_str().unwrap_or_default();
            let rejection = Rejection {
                run: run.id,
                step: i.step_id,
                reason: &reason,
                by,
                comment,
            };
            keep_blocked_rejected(svc, run.ticket_id, &rejection)
        }
    }
}

/// What an answer did to the run.
enum Resolved {
    /// The run goes on.
    Goes,
    /// A person rejected an approval with no `failed` edge: the run ended.
    Rejected { reason: String },
}

/// A rejection that ended a run, as the ticket records it.
struct Rejection<'a> {
    run: i64,
    step: i64,
    reason: &'a str,
    by: &'a str,
    comment: &'a str,
}

/// Keep the run's ticket blocked after a person rejected its approval, with
/// the rejection as its reason. A ticket that is not blocked belongs to its
/// job, running or next: only the event is recorded here, and the job blocks
/// the ticket when it sees the run (`graph_run`, `end_ticket`). `blocked` in
/// the event says which.
fn keep_blocked_rejected(svc: &Services, ticket_id: i64, r: &Rejection<'_>) -> Result<Settled> {
    let ticket = svc.store.get(ticket_id)?.context("no such ticket")?;
    let mut ticket = Box::new(ticket);
    let blocked = ticket.state == State::Blocked;
    let payload = json!({ "by": r.by, "comment": r.comment, "blocked": blocked });
    let at = (r.run, Some(r.step));
    if !blocked {
        svc.store.run_event(ticket_id, at, "REJECTED", &payload)?;
        return Ok(Settled::Running);
    }
    // `blocked_from` stays: unblocking goes back to a step state, and the
    // next drive starts a new run.
    ticket.reason = Some(r.reason.to_owned());
    ticket.blocked_at = Some(crate::db::now());
    svc.store
        .save_with_event(&mut ticket, Some(at), "REJECTED", &payload)?;
    let reason = r.reason.to_owned();
    Ok(Settled::Rejected { ticket, reason })
}

/// Unblock the run's ticket after its intervention was answered, so it goes on.
fn unblock_answered(
    svc: &Services,
    ticket_id: i64,
    by: &str,
    also: impl FnOnce(&Ticket) -> Result<()>,
) -> Result<Settled> {
    let ticket = svc.store.get(ticket_id)?.context("no such ticket")?;
    if ticket.state != State::Blocked {
        return Ok(Settled::Running);
    }
    let mut ticket = Box::new(ticket);
    unblock(&mut ticket);
    let unblocked = json!({ "to": ticket.state, "by": by });
    let note = Note::of("UNBLOCKED", &unblocked);
    svc.store.save_with(&mut ticket, Some(&note), also)?;
    Ok(Settled::Unblocked(ticket))
}

/// An input form's required fields are filled in.
fn check_answer(graph: &Graph, i: &Intervention, response: &Value) -> Result<()> {
    let Some(NodeKind::Human(h)) = graph.node(&i.node).map(|n| &n.kind) else {
        return Ok(());
    };
    if h.ask == HumanKind::Approval && response["approved"].as_bool().is_none() {
        bail!("say whether you approve");
    }
    for f in h.fields.iter().filter(|f| f.required) {
        let given = &response["values"][&f.name];
        if given.is_null() || given.as_str().is_some_and(|s| s.trim().is_empty()) {
            bail!("fill in {}", f.name);
        }
    }
    Ok(())
}

/// Act on an answer: a human step completes; a stopped step runs again.
fn resolve(
    svc: &Services,
    run: &Run,
    graph: &Graph,
    i: &Intervention,
    response: &Value,
) -> Result<Resolved> {
    let step = svc.store.step(i.step_id)?.context("the step is gone")?;
    let payload = json!({ "id": i.id, "kind": i.kind, "response": response });
    svc.store.run_event(
        run.ticket_id,
        (run.id, Some(step.id)),
        "INTERVENTION_ANSWERED",
        &payload,
    )?;
    match i.kind {
        InterventionKind::Approval | InterventionKind::Input => {
            complete_human(svc, run, graph, &step, response)
        }
        InterventionKind::Question | InterventionKind::Unblock => {
            retry(svc, run, &step).map(|()| Resolved::Goes)
        }
    }
}

fn complete_human(
    svc: &Services,
    run: &Run,
    graph: &Graph,
    step: &StepRun,
    response: &Value,
) -> Result<Resolved> {
    let approved = response["approved"].as_bool().unwrap_or(true);
    let mut outputs: Map<String, Value> =
        response["values"].as_object().cloned().unwrap_or_default();
    outputs.insert("approved".into(), json!(approved));
    if let Some(comment) = response["comment"].as_str() {
        outputs.insert("comment".into(), json!(comment));
    }
    let rejected_edge = graph.outgoing(&step.node).any(|e| e.on == EdgeOn::Failed);
    if !approved && !rejected_edge {
        let approval = matches!(graph.node(&step.node).map(|n| &n.kind),
            Some(NodeKind::Human(h)) if h.ask == HumanKind::Approval);
        return end_rejected(svc, run, approval, response);
    }
    let kind = if approved {
        OutcomeKind::Completed
    } else {
        OutcomeKind::Failed
    };
    let outcome = Outcome {
        outputs,
        summary: response["comment"].as_str().unwrap_or_default().to_owned(),
        ..Outcome::of(kind)
    };
    // A person answered a ticket that goes on.
    let settle = Settle {
        step,
        outcome: &outcome,
        pending: true,
    };
    settle_waiting(svc, run, graph, &settle)?;
    Ok(Resolved::Goes)
}

/// A person rejected a human step with no `failed` edge: the run ends,
/// cancelled, with the rejection and its comment as the reason. `rejected`
/// in its `RUN_FINISHED` event tells it from a run that ended on a
/// `cancelled` end step, and `pending` says the ticket still has to stop
/// for it.
fn end_rejected(svc: &Services, run: &Run, approval: bool, response: &Value) -> Result<Resolved> {
    let comment = response["comment"].as_str().unwrap_or_default().trim();
    let what = if approval {
        "the approval was rejected"
    } else {
        "the request was rejected"
    };
    let reason = if comment.is_empty() {
        what.to_owned()
    } else {
        format!("{what}: {comment}")
    };
    let status = RunStatus::Cancelled;
    svc.store.end_run(run.id, status, Some(&reason))?;
    svc.store.run_event(
        run.ticket_id,
        (run.id, None),
        "RUN_FINISHED",
        &json!({ "status": status, "why": reason, "rejected": true, "pending": true }),
    )?;
    Ok(Resolved::Rejected { reason })
}

/// How a run that ended without success was recorded.
pub(super) struct Ending {
    /// A person rejected a human step that had no `failed` edge.
    pub rejected: bool,
    /// The ticket stopped for a person since the run ended, or nothing
    /// waited for it to stop: driving it again means that a person let it
    /// go on.
    pub stopped_since: bool,
}

/// How `run` ended, from its `RUN_FINISHED` event; `None` when it has none
/// (an end the job saw at once). Only an event marked `pending` (an end no
/// job saw: an answer or a rejection) waits for the ticket to stop; any
/// other, including every event written before the marker existed, lets
/// the next drive start a new run as it always did.
pub(super) fn ending(svc: &Services, run: &Run) -> Result<Option<Ending>> {
    let Some(end) = svc
        .store
        .last_run_event(run.ticket_id, run.id, "RUN_FINISHED")?
    else {
        return Ok(None);
    };
    let rejected = end.payload["rejected"].as_bool() == Some(true);
    let pending = end.payload["pending"].as_bool() == Some(true);
    let stopped_since = !pending
        || svc
            .store
            .stop_events(run.ticket_id, end.id)?
            .iter()
            .any(stopped);
    Ok(Some(Ending {
        rejected,
        stopped_since,
    }))
}

/// Whether an event left the ticket stopped for a person.
fn stopped(e: &crate::db::Event) -> bool {
    let to = |s: State| e.payload["to"] == json!(s);
    match e.kind.as_str() {
        "STATE" => to(State::Blocked) || to(State::Cancelled),
        "CANCELLED" => true,
        "REJECTED" => e.payload["blocked"].as_bool() == Some(true),
        _ => false,
    }
}

/// A waiting step to end, and how.
struct Settle<'a> {
    step: &'a StepRun,
    outcome: &'a Outcome,
    /// The ticket goes on, so a run this ends still has to stop it.
    pending: bool,
}

/// End a waiting step with its outcome and apply what follows.
fn settle_waiting(svc: &Services, run: &Run, graph: &Graph, settle: &Settle<'_>) -> Result<()> {
    let Settle {
        step,
        outcome,
        pending,
    } = *settle;
    let next = follow(graph, &svc.store.steps(run.id)?, &step.plan(), outcome);
    let status = if outcome.kind == OutcomeKind::Failed {
        StepStatus::Failed
    } else {
        StepStatus::Done
    };
    let finish = Finish {
        step: step.id,
        expected: StepStatus::Waiting,
        status,
        outcome,
    };
    let finished = svc.store.finish_step(run.id, &finish, &next)?;
    // An answer that ends the run ends it while no job runs it: the event
    // lets the next job stop the ticket for it rather than start over. A
    // ticket that ended already (its review wait closed by a cancel) has
    // nothing left to stop, and a person who reopens it gets a new run.
    if let Some((status, why)) = next.finish.as_ref().filter(|_| finished) {
        svc.store.run_event(
            run.ticket_id,
            (run.id, None),
            "RUN_FINISHED",
            &json!({ "status": status, "why": why, "pending": pending }),
        )?;
    }
    open_for_new_steps(svc, run, graph)
}

/// Run a stopped step again, as a new attempt that follows from it.
fn retry(svc: &Services, run: &Run, step: &StepRun) -> Result<()> {
    let attempts = svc.store.steps(run.id)?;
    let last = attempts
        .iter()
        .filter(|s| s.node == step.node && s.visit == step.visit)
        .map(|s| s.attempt)
        .max()
        .unwrap_or(step.attempt);
    let next = Advance {
        create: vec![NewStep {
            node: step.node.clone(),
            visit: step.visit,
            attempt: last + 1,
            status: StepStatus::Pending,
            outcome: None,
            from_step: Some(step.id),
        }],
        ..Advance::default()
    };
    let outcome = step.outcome.clone().unwrap_or_default();
    let finish = Finish {
        step: step.id,
        expected: StepStatus::Waiting,
        status: StepStatus::Failed,
        outcome: &outcome,
    };
    svc.store.finish_step(run.id, &finish, &next)?;
    Ok(())
}

/// How the wait for a pull request's review ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewEnd {
    /// The pull request merged: the ticket is done.
    Merged,
    /// The pull request or the issue closed, or a person cancelled the ticket.
    Closed,
    /// New feedback, or the operator's guidance: the work goes on.
    Changes,
}

impl ReviewEnd {
    /// The `result` a review step reports, which the edges after it test.
    const fn result(self) -> &'static str {
        match self {
            Self::Merged => "merged",
            Self::Closed => "closed",
            Self::Changes => "changes",
        }
    }

    /// How the ticket's run ends with it; none when the work goes on.
    const fn run_ends(self) -> Option<RunStatus> {
        match self {
            Self::Merged => Some(RunStatus::Succeeded),
            Self::Closed => Some(RunStatus::Cancelled),
            Self::Changes => None,
        }
    }
}

/// End the review wait of a ticket's run with what happened outside it, and the
/// run itself when the ticket ended, at whatever step it was. For the save of
/// the ticket ([`crate::db::Store::save_with`]).
pub fn end_review(svc: &Services, ticket: &Ticket, end: ReviewEnd) -> Result<()> {
    let Some(run) = svc.store.active_run(ticket.id)? else {
        return Ok(());
    };
    let graph = run_graph(svc, &run)?;
    for step in waiting_reviews(&graph, &svc.store.steps(run.id)?) {
        let mut outcome = Outcome::of(OutcomeKind::Completed);
        let result = json!(end.result());
        outcome.outputs.insert("result".into(), result);
        let settle = Settle {
            step,
            outcome: &outcome,
            pending: end == ReviewEnd::Changes,
        };
        settle_waiting(svc, &run, &graph, &settle)?;
    }
    match end.run_ends() {
        Some(status) => end_with_ticket(svc, ticket, &run, status),
        None => Ok(()),
    }
}

/// End the run of a ticket that is done or cancelled the same way.
fn end_with_ticket(svc: &Services, ticket: &Ticket, run: &Run, status: RunStatus) -> Result<()> {
    // Ending the review wait may have led to a successful end, in a workflow
    // that does not tell a closed pull request apart. Its ticket was cancelled
    // all the same, and must get a new run when a person reopens it.
    let still = svc.store.run(run.id)?.is_some_and(|r| {
        r.status.is_active() || (status == RunStatus::Cancelled && r.status == RunStatus::Succeeded)
    });
    if still {
        let why = format!("the ticket is {}", ticket.state);
        svc.store.end_run(run.id, status, Some(&why))?;
        svc.store.run_event(
            ticket.id,
            (run.id, None),
            "RUN_FINISHED",
            &json!({ "status": status, "why": why }),
        )?;
    }
    Ok(())
}
