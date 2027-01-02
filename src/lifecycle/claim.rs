//! Claims shared with other installations (`intake.shared_claims`): a ticket
//! claims its issue before anything is done for it, so before any agent turn,
//! and the scheduler lets the claim go once the ticket is finished. What a
//! claim is, and how one installation wins it, is in `forge::claim`.
//!
//! A ticket that is blocked or waits keeps its claim: it is still this
//! installation's work. A finished one lets it go, except a DONE ticket whose
//! issue stays open (Jira, `tickets_from`) or that ended without a pull
//! request (an analysis), or whose GitHub issue the merge left open: nothing
//! closes that issue, so its ref keeps the other installations off it until a
//! person releases it (`amaru claims release`).

use super::{Job, Services, WORKING_LABEL, blocked};
use crate::db::Conflict;
use crate::{
    forge::{
        IssueRef, Kind,
        claim::{self, Claim, Claimed},
        is_not_found,
    },
    scheduler::log_err,
    ticket::{Origin, State, Ticket},
};
use anyhow::{Result, bail};
use serde_json::json;

/// This installation, as its claims name it.
pub struct Installation {
    /// Kept in the store; only this installation has it.
    pub id: String,
    /// What people read: `<bot_login>@<name>`, the name being
    /// `installation_name` or else the start of the id.
    pub name: String,
}

pub fn installation(svc: &Services) -> Result<Installation> {
    let id = svc.store.installation_id()?;
    let daemon = &svc.settings.daemon;
    let bot = daemon.bot_login.as_deref().unwrap_or("amaru");
    let shown = daemon
        .installation_name
        .clone()
        .unwrap_or_else(|| id.chars().take(SHORT_ID).collect());
    Ok(Installation {
        name: format!("{bot}@{shown}"),
        id,
    })
}

/// The characters of the installation id a claim shows when the installation
/// has no name: enough to tell installations apart, as a short commit hash
/// does.
const SHORT_ID: usize = 8;

impl Job<'_> {
    /// [`hold_claim`](Self::hold_claim), which ends the job when the ticket
    /// stops: false then.
    pub(super) async fn claim_first(&mut self) -> Result<bool> {
        match self.hold_claim().await {
            Ok(go_on) => Ok(go_on),
            Err(_) if self.is_cancelled() => Box::pin(self.halt()).await.map(|()| false),
            Err(e) => Box::pin(self.stop(e)).await.map(|()| false),
        }
    }

    /// Claim the ticket's issue when the project shares its repository with
    /// other installations. False when another installation holds it: the
    /// ticket is cancelled then, or blocked when it has work here already
    /// ([`lose_claim`](Self::lose_claim)). Blocked when the account may not
    /// make the claim: no work starts unclaimed.
    ///
    /// Three GitHub calls to win a claim, five to lose one; none once the
    /// ticket holds it.
    async fn hold_claim(&mut self) -> Result<bool> {
        if !self.project.intake.shared_claims || self.ticket.claim.is_some() {
            return Ok(true);
        }
        let Some(name) = self.claim_name() else {
            return Ok(true);
        };
        let me = installation(self.svc)?;
        let claim = Claim {
            name,
            installation: me.id,
            holder: me.name,
            since: crate::db::now(),
        };
        if !self.make_claim(&claim).await? {
            return Ok(false);
        }
        self.ticket.claim = Some(claim.name.as_str().into());
        let payload = json!({ "claim": claim.name, "holder": claim.holder });
        self.note_event("CLAIMED", &payload);
        self.save()?;
        Ok(true)
    }

    /// The ticket's claim; a Jira ticket saved without its key is named by
    /// the project's tracker.
    fn claim_name(&self) -> Option<String> {
        self.ticket.claim_name().or_else(|| {
            let provider = self.project.provider();
            let jira = self.ticket.kind == Kind::Jira && provider.kind() == Kind::Jira;
            jira.then(|| claim::name(&provider.issue(self.ticket.number)))
        })
    }

    /// Make `claim`, or learn that this installation made it before: false
    /// when another one holds it.
    async fn make_claim(&mut self, claim: &Claim) -> Result<bool> {
        let repo = &self.project.repo;
        let base = &self.project.base_branch;
        match self.svc.forge.create_claim(repo, base, claim).await? {
            Claimed::Made => self.log(&format!("claimed {} in {repo}", claim.name)),
            Claimed::NoAccess => {
                return Err(blocked(format!(
                    "intake.shared_claims: the account may not create the claim refs in {repo}, \
                     which needs the Write role there; no work starts without a claim"
                )));
            }
            Claimed::Taken => match self.svc.forge.claim(repo, &claim.name).await? {
                // Made before a restart that came before the ticket was saved.
                Some(held) if held.installation == claim.installation => {
                    self.log(&format!("holds the claim {} already", claim.name));
                }
                Some(held) => return self.lose_claim(&held).map(|()| false),
                // Released between the two calls: the next try may win it.
                None => bail!("the claim {} of {repo} went as it was read", claim.name),
            },
        }
        Ok(true)
    }

    /// Another installation, or a person, holds the issue. A ticket that has
    /// not started stops before any work, without a word or a label on the
    /// issue, which is theirs: it is only cancelled. One with work
    /// here already ([`started_here`](Self::started_here)) is blocked with the
    /// holder's name instead, so that a person decides whose work goes on.
    fn lose_claim(&mut self, held: &Claim) -> Result<()> {
        let holder = if held.holder.is_empty() {
            "someone else"
        } else {
            &held.holder
        };
        let since = if held.since.is_empty() {
            String::new()
        } else {
            format!(" since {}", held.since)
        };
        let reason = format!("claimed by {holder}{since}");
        let payload = json!({ "claim": held.name, "holder": held.holder, "since": held.since });
        self.note_event("CLAIM_LOST", &payload);
        // A working label on the issue is the winner's now, also when this
        // ticket put one on in an earlier run: it stays when this one stops.
        self.ticket.labels.retain(|l| l != WORKING_LABEL);
        if self.started_here()? {
            self.log(&format!("{reason}, with work here already; blocked"));
            return Err(blocked(format!(
                "{reason}, after this installation started on the issue. Releasing the claim \
                 (`amaru claims release {} {}`) lets the ticket go on here; cancelling the \
                 ticket leaves the issue to them",
                self.project.repo, held.name
            )));
        }
        // Not started: no run to end and no worktree to remove, and nothing
        // on the issue is this ticket's.
        self.log(&format!("{reason}; stopped"));
        self.ticket.reason = Some(reason);
        self.transition(State::Cancelled)
    }

    /// Whether the ticket has work here: a worktree, a workflow run, or a
    /// branch or pull request of its own, as after a retry. An adopted ticket
    /// is queued with the pull request and the branch it adopts, so only a
    /// worktree or a run counts for it.
    fn started_here(&self) -> Result<bool> {
        let t = &self.ticket;
        if t.worktree.is_some() {
            return Ok(true);
        }
        let query = crate::db::RunQuery {
            ticket: Some(t.id),
            limit: 1,
            ..crate::db::RunQuery::default()
        };
        if self.svc.store.runs(&query)?.1 > 0 {
            return Ok(true);
        }
        Ok(t.origin != Origin::Adopted && (t.pr().is_some() || t.branch.is_some()))
    }
}

/// The claims in `repo`, as `amaru claims` lists them: one GitHub call for
/// the list, and two for each claim. A claim released as it is read is left
/// out.
pub async fn claims_of(svc: &Services, repo: &str) -> Result<Vec<Claim>> {
    let mut found = Vec::new();
    for name in svc.forge.claims(repo).await? {
        found.extend(svc.forge.claim(repo, &name).await?);
    }
    Ok(found)
}

/// Delete the claim `name` of `repo` for a person, as `amaru claims release`
/// does; `name` may be the whole ref. False when it was gone already. A ticket
/// of this installation that still works on the issue goes on: release only
/// the claims nobody works under.
pub async fn release_by_hand(svc: &Services, repo: &str, name: &str) -> Result<bool> {
    let name = name.strip_prefix(claim::PREFIX).unwrap_or(name);
    if name.is_empty() || name.contains('/') {
        bail!("{name:?} is not a claim: give its name, such as github-12, or its ref");
    }
    svc.forge.release_claim(repo, name).await
}

/// Let go of the claims of finished tickets: delete the ref when this
/// installation holds it and no other ticket here uses it, or keep it for an
/// issue that nothing closes. Run on every poll; it reads the store only, and
/// calls GitHub three times per claim to delete (read the ref and its commit,
/// then delete), and for a merged ticket once more first, to read whether the
/// merge closed its issue. Tickets with a job running are left to it.
pub async fn release_claims(svc: &Services, running: &[i64]) -> Result<()> {
    for mut ticket in svc.store.claims_to_release()? {
        if running.contains(&ticket.id) {
            continue;
        }
        // One claim that cannot be let go must not keep the others: it is
        // tried again on the next poll.
        log_err(
            release(svc, &mut ticket).await,
            &format!("{}: cannot release its claim", ticket.reference()),
        );
    }
    Ok(())
}

/// Whether a finished ticket keeps its claim: its issue stays open after the
/// work, so only the claim keeps the other installations from doing it again.
/// A GitHub issue that its merge left open is found by [`left_open`].
fn keeps_claim(ticket: &Ticket) -> bool {
    ticket.state == State::Done && (ticket.kind.stays_open() || ticket.pr().is_none())
}

async fn release(svc: &Services, ticket: &mut Ticket) -> Result<()> {
    let Some(name) = ticket.claim.clone() else {
        return Ok(());
    };
    let (kind, payload) = if keeps_claim(ticket) {
        ("CLAIM_KEPT", json!({ "claim": name }))
    } else if let Some(open) = left_open(svc, ticket, &name).await? {
        match open {
            LeftOpen::LookAgain => return Ok(()),
            LeftOpen::Keep => {
                let why = "the issue stayed open after the merge";
                ("CLAIM_KEPT", json!({ "claim": name, "why": why }))
            }
        }
    } else if let Some(why) = not_to_delete(svc, ticket, &name).await? {
        ("CLAIM_LEFT", json!({ "claim": name, "why": why }))
    } else if still_finished(svc, ticket)? {
        return delete(svc, ticket, &name).await;
    } else {
        // Started again since it was read: its job holds the claim now.
        return Ok(());
    };
    ticket.claim = None;
    svc.store.save(ticket)?;
    svc.store.event(ticket.id, kind, &payload)
}

/// How many polls find the issue of a merged ticket still open before its
/// claim is kept: GitHub may close it a little after the merge.
const OPEN_LOOKS: usize = 3;

/// What to do with the claim of a merged ticket whose issue is still open.
enum LeftOpen {
    /// Look again on a later poll: GitHub may not have closed it yet.
    LookAgain,
    /// Keep the ref, as for an issue that nothing closes: the merged work
    /// must not be done a second time by another installation, which has no
    /// hold of its own on the issue (`review::finish`).
    Keep,
}

/// Whether the GitHub issue of a merged ticket stayed open, as when the pull
/// request only refers to it or merged into another branch than the default
/// one. None when it closed, or for another ticket: its claim may go then.
/// One GitHub call per poll, on at most [`OPEN_LOOKS`] polls.
async fn left_open(svc: &Services, ticket: &Ticket, name: &str) -> Result<Option<LeftOpen>> {
    if ticket.state != State::Done || !matches!(ticket.issue(), Some(IssueRef::GitHub(_))) {
        return Ok(None);
    }
    let Some(item) = ticket.forge_item() else {
        return Ok(None);
    };
    let open = match svc.source.issue(&item.repo, item.number).await {
        Ok(issue) => issue.open,
        // Deleted, or moved to another repository: nobody works on it here.
        Err(e) if is_not_found(&e) => false,
        Err(e) => return Err(e),
    };
    if !open {
        return Ok(None);
    }
    let looks = svc.store.events_of_kind(ticket.id, "CLAIM_LOOKS")?.len() + 1;
    if looks >= OPEN_LOOKS {
        return Ok(Some(LeftOpen::Keep));
    }
    let payload = json!({ "claim": name, "looks": looks });
    svc.store.event(ticket.id, "CLAIM_LOOKS", &payload)?;
    Ok(Some(LeftOpen::LookAgain))
}

/// Delete the claim `name` of the finished `ticket`, and forget it.
async fn delete(svc: &Services, ticket: &mut Ticket, name: &str) -> Result<()> {
    let deleted = svc.forge.release_claim(&ticket.repo, name).await?;
    crate::scheduler::log(&format!("{}: released {name}", ticket.reference()));
    let payload = json!({ "claim": name, "gone_already": !deleted });
    ticket.claim = None;
    match svc.store.save(ticket) {
        Ok(()) => svc.store.event(ticket.id, "CLAIM_RELEASED", &payload),
        Err(e) if e.is::<Conflict>() => forget_gone_claim(svc, ticket.id, name, &payload),
        Err(e) => Err(e),
    }
}

/// Whether the stored ticket is still the finished one `ticket` was read as:
/// a person may have retried it meanwhile.
fn still_finished(svc: &Services, ticket: &Ticket) -> Result<bool> {
    let stored = svc.store.get(ticket.id)?;
    Ok(stored.is_some_and(|t| t.version == ticket.version && t.state.is_terminal()))
}

/// The claim `name` of ticket `id` was deleted, but the ticket changed in
/// the meantime, as when a person retried it: if it still names the claim,
/// forget it, so that its next job claims again instead of working under a
/// claim that is gone. Tried a few times against a job that saves it too.
fn forget_gone_claim(
    svc: &Services,
    id: i64,
    name: &str,
    payload: &serde_json::Value,
) -> Result<()> {
    for _ in 0..3 {
        let Some(mut stored) = svc.store.get(id)? else {
            return Ok(());
        };
        if stored.claim.as_deref() != Some(name) {
            return svc.store.event(id, "CLAIM_RELEASED", payload);
        }
        stored.claim = None;
        match svc.store.save(&mut stored) {
            Ok(()) => return svc.store.event(id, "CLAIM_RELEASED", payload),
            Err(e) if e.is::<Conflict>() => {}
            Err(e) => return Err(e),
        }
    }
    bail!("ticket {id} keeps changing: it may still name the released claim {name}")
}

/// Why the finished `ticket` must leave the claim `name` on GitHub, if it
/// must: another unfinished ticket here is for the same issue (claimed again
/// after a cancel, it works under this claim, or soon will), or the claim is
/// not this installation's any more (a person released it, and someone else
/// claimed the issue since). Two GitHub calls to read the claim, none when
/// another ticket here has the issue.
async fn not_to_delete(svc: &Services, ticket: &Ticket, name: &str) -> Result<Option<String>> {
    let here = svc.store.unfinished()?.into_iter().find(|t| {
        t.id != ticket.id
            && t.repo.eq_ignore_ascii_case(&ticket.repo)
            && (t.claim.as_deref() == Some(name) || t.claim_name().as_deref() == Some(name))
    });
    if let Some(other) = here {
        return Ok(Some(format!("ticket {} works on the issue", other.id)));
    }
    let me = svc.store.installation_id()?;
    Ok(match svc.forge.claim(&ticket.repo, name).await? {
        Some(held) if held.installation == me => None,
        Some(held) if held.holder.is_empty() => Some("someone else holds it".into()),
        Some(held) => Some(format!("{} holds it", held.holder)),
        None => Some("it is gone already".into()),
    })
}

#[cfg(test)]
mod tests;
