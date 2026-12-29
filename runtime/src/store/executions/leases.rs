//! The Leases of the attempts. A Lease ends in the change that takes the attempt
//! from its Host, whatever made that change.

use super::{alter, lock, lock_one};
use crate::{
    domain::{
        Answer, Claim, Ended, Execution, Kept, Lease, Leases, Lost, NotNow, ReadGraph, Refusal,
        Reported, Signal, StepState,
    },
    store::{
        Change, Database, StoreError, commands::in_change, database::with_pool, failed, random,
    },
};
use amaru_workflow::{model::Graph, plan::Outcome};
use chrono::{DateTime, SubsecRound as _, TimeDelta, Utc};

const NOT_HELD: &str = "this Host does not hold the attempt any more";
const NOT_NOW: &str = "the attempt is not in a state for this";

/// End the Lease of an attempt, if it has one.
pub(super) async fn end(
    change: &mut Change,
    execution: &str,
    attempt: i64,
    now: DateTime<Utc>,
) -> Result<(), StoreError> {
    const END: &str = "UPDATE leases SET ended_at = $1 \
        WHERE execution_id = $2 AND attempt = $3 AND ended_at IS NULL";
    in_change!(change, connection => {
        let end = sqlx::query(END).bind(now).bind(execution).bind(attempt);
        end.execute(connection).await?;
    });
    Ok(())
}

/// Whether `claim` is the current Lease.
async fn is_held(
    change: &mut Change,
    claim: &Claim,
    now: DateTime<Utc>,
) -> Result<bool, StoreError> {
    const HELD: &str = "SELECT count(*) FROM leases WHERE execution_id = $1 AND attempt = $2 \
        AND host_id = $3 AND fencing = $4 AND ended_at IS NULL AND expires_at > $5";
    let found: i64 = in_change!(change, connection => {
        let held = sqlx::query_scalar(HELD).bind(&claim.execution).bind(claim.attempt);
        let held = held.bind(&claim.host).bind(claim.fencing).bind(now);
        held.fetch_one(connection).await?
    });
    Ok(found > 0)
}

/// How many Leases the attempt got after `claim`, or `None` when that is none of
/// them.
async fn later_ones(change: &mut Change, claim: &Claim) -> Result<Option<usize>, StoreError> {
    const ALL: &str = "SELECT host_id, fencing FROM leases \
        WHERE execution_id = $1 AND attempt = $2 ORDER BY fencing DESC";
    let all: Vec<(String, i64)> = in_change!(change, connection => {
        let all = sqlx::query_as(ALL).bind(&claim.execution).bind(claim.attempt);
        all.fetch_all(connection).await?
    });
    let is_it = |(host, fencing): &(String, i64)| *host == claim.host && *fencing == claim.fencing;
    Ok(all.iter().position(is_it))
}

async fn add(change: &mut Change, lease: &Lease, step: &str) -> Result<i64, StoreError> {
    const ADD: &str = "INSERT INTO leases (id, execution_id, attempt, step, host_id, fencing, \
        expires_at, created_at) SELECT $1, $2, $3, $4, $5, coalesce(max(fencing), 0) + 1, $6, $7 \
        FROM leases WHERE execution_id = $2 AND step = $4 RETURNING fencing";
    let claim = &lease.claim;
    Ok(in_change!(change, connection => {
        let add = sqlx::query_scalar(ADD).bind(&lease.id).bind(&claim.execution);
        let add = add.bind(claim.attempt).bind(step).bind(&claim.host);
        let add = add.bind(lease.expires_at).bind(Utc::now());
        add.fetch_one(connection).await?
    }))
}

/// Keep a result that comes too late. The first one of a Lease is enough.
async fn add_stale(change: &mut Change, claim: &Claim, outcome: &Outcome) -> Result<(), Refusal> {
    const ADD: &str = "INSERT INTO stale_results (execution_id, attempt, host_id, fencing, \
        outcome, created_at) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING";
    let outcome = serde_json::to_string(outcome).map_err(|e| failed(e.into()))?;
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&claim.execution).bind(claim.attempt);
        let add = add.bind(&claim.host).bind(claim.fencing).bind(outcome).bind(Utc::now());
        add.execute(connection).await.map_err(StoreError::from)?;
    });
    Ok(())
}

const fn not_now(error: NotNow) -> Refusal {
    match error {
        NotNow::Unknown => Refusal::NotFound,
        NotNow::Ending | NotNow::State(_) => Refusal::Conflict(NOT_NOW),
    }
}

/// Take `signal` about the attempt of an Execution that is locked.
async fn say(
    change: &mut Change,
    (execution, attempt): (&str, i64),
    read: ReadGraph<'_>,
    signal: Signal,
) -> Result<Kept, Refusal> {
    let step = |graph: &Graph, it: &mut Execution| {
        let taken = it.take(graph, attempt, signal.clone());
        taken.map_err(not_now)
    };
    Box::pin(alter(change, execution, (read, &step))).await
}

/// Take `signal` from the Host that holds the attempt.
async fn say_as_holder(
    change: &mut Change,
    claim: &Claim,
    (read, now): (ReadGraph<'_>, DateTime<Utc>),
    signal: Signal,
) -> Result<Kept, Refusal> {
    lock_one(change, &claim.execution).await?;
    if !is_held(change, claim, now).await? {
        return Err(Refusal::Conflict(NOT_HELD));
    }
    let of = (claim.execution.as_str(), claim.attempt);
    say(change, of, read, signal).await
}

async fn set_deadline(
    change: &mut Change,
    claim: &Claim,
    deadline: DateTime<Utc>,
) -> Result<(), StoreError> {
    const SET: &str = "UPDATE leases SET deadline = $1 \
        WHERE execution_id = $2 AND attempt = $3 AND ended_at IS NULL";
    in_change!(change, connection => {
        let set = sqlx::query(SET).bind(deadline).bind(&claim.execution);
        set.bind(claim.attempt).execute(connection).await?;
    });
    Ok(())
}

async fn attempt_of(
    change: &mut Change,
    (execution, attempt): (&str, i64),
) -> Result<Option<crate::domain::Attempt>, Refusal> {
    let all = super::load(change, execution).await?.execution.attempts;
    Ok(all.into_iter().find(|one| one.number == attempt))
}

/// Say what a result is that the holder did not send, and record a stale one. Only
/// who had a Lease of the attempt can have a result.
async fn late(change: &mut Change, claim: &Claim, outcome: &Outcome) -> Result<Reported, Refusal> {
    let of = (claim.execution.as_str(), claim.attempt);
    let attempt = attempt_of(change, of).await?.ok_or(Refusal::NotFound)?;
    let later = later_ones(change, claim).await?;
    let later = later.ok_or(Refusal::Conflict(NOT_HELD))?;
    let is_known = attempt.state.is_over() && attempt.outcome.as_ref() == Some(outcome);
    if is_known && later == 0 {
        return Ok(Reported::Again);
    }
    add_stale(change, claim, outcome).await?;
    Ok(Reported::Stale)
}

/// The execution, the attempt and the id of each Lease of `lost`.
async fn find_lost(
    db: &Database,
    lost: Lost<'_>,
    now: DateTime<Utc>,
) -> Result<Vec<(String, i64, String)>, StoreError> {
    const EXPIRED: &str = "SELECT execution_id, attempt, id FROM leases \
        WHERE ended_at IS NULL AND expires_at <= $1 ORDER BY expires_at";
    const OVERDUE: &str = "SELECT execution_id, attempt, id FROM leases \
        WHERE ended_at IS NULL AND deadline <= $1 ORDER BY deadline";
    const OF_HOST: &str = "SELECT execution_id, attempt, id FROM leases \
        WHERE ended_at IS NULL AND host_id = $1 ORDER BY id";
    Ok(with_pool!(db, read, pool => match lost {
        Lost::Expired => sqlx::query_as(EXPIRED).bind(now).fetch_all(pool).await?,
        Lost::Overdue => sqlx::query_as(OVERDUE).bind(now).fetch_all(pool).await?,
        Lost::Host(host) => sqlx::query_as(OF_HOST).bind(host).fetch_all(pool).await?,
    }))
}

/// Whether the Lease `id` is still lost: it can have been renewed, or ended, since
/// it was found.
async fn is_lost(
    change: &mut Change,
    id: &str,
    lost: Lost<'_>,
    now: DateTime<Utc>,
) -> Result<bool, StoreError> {
    // Lock the row, so that no renewal comes in between.
    const OPEN: &str = "UPDATE leases SET ended_at = ended_at \
        WHERE id = $1 AND ended_at IS NULL";
    const EXPIRED: &str = "UPDATE leases SET ended_at = ended_at \
        WHERE id = $1 AND ended_at IS NULL AND expires_at <= $2";
    let found = in_change!(change, connection => {
        let lock = match lost {
            Lost::Expired => sqlx::query(EXPIRED).bind(id).bind(now),
            // Neither the Host nor the deadline of a Lease changes.
            Lost::Overdue | Lost::Host(_) => sqlx::query(OPEN).bind(id),
        };
        lock.execute(connection).await?.rows_affected()
    });
    Ok(found > 0)
}

async fn end_one(
    db: &Database,
    (execution, attempt, id): &(String, i64, String),
    (lost, now): (Lost<'_>, DateTime<Utc>),
    read: ReadGraph<'_>,
) -> Result<bool, Refusal> {
    let mut change = db.change().await?;
    let of = (execution.as_str(), *attempt);
    // It can be gone since it was found, with its Lease.
    if !lock(&mut change, execution).await? || !is_lost(&mut change, id, lost, now).await? {
        return Ok(false);
    }
    let state = attempt_of(&mut change, of).await?.map(|one| one.state);
    let signal = match (state, lost) {
        (Some(StepState::Leased), _) => Signal::Release,
        (_, Lost::Overdue) => Signal::TimeOut,
        (_, Lost::Expired | Lost::Host(_)) => Signal::Interrupt,
    };
    say(&mut change, of, read, signal).await?;
    change.commit().await?;
    Ok(true)
}

async fn embedded(db: &Database) -> Result<String, Refusal> {
    const ADD: &str = "INSERT INTO hosts (id, name, embedded, created_at) \
        VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING";
    const FIND: &str = "SELECT id FROM hosts WHERE embedded";
    let id = random::ulid(Utc::now()).map_err(failed)?;
    let mut change = db.change().await?;
    let found: String = in_change!(&mut change, connection => {
        let add = sqlx::query(ADD).bind(id).bind("This machine").bind(true).bind(Utc::now());
        add.execute(&mut *connection).await.map_err(StoreError::from)?;
        let found = sqlx::query_scalar(FIND).fetch_one(connection).await;
        found.map_err(StoreError::from)?
    });
    change.commit().await?;
    Ok(found)
}

impl Leases for Database {
    fn embedded_host(&self) -> Answer<'_, String> {
        Box::pin(embedded(self))
    }

    fn lease<'a>(
        &'a self,
        of: (&'a str, i64),
        host: &'a str,
        read: ReadGraph<'a>,
        (now, period): (DateTime<Utc>, TimeDelta),
    ) -> Answer<'a, Lease> {
        Box::pin(async move {
            let mut change = self.change().await?;
            lock_one(&mut change, of.0).await?;
            let kept = say(&mut change, of, read, Signal::Lease).await?;
            let attempts = kept.execution.attempts;
            let one = attempts.into_iter().find(|one| one.number == of.1);
            let mut lease = Lease {
                id: random::ulid(now).map_err(failed)?,
                claim: Claim {
                    execution: of.0.to_owned(),
                    attempt: of.1,
                    host: host.to_owned(),
                    fencing: 0,
                },
                expires_at: (now + period).trunc_subsecs(6),
            };
            let step = one.ok_or(Refusal::NotFound)?.step;
            lease.claim.fencing = add(&mut change, &lease, &step).await?;
            change.commit().await?;
            Ok(lease)
        })
    }

    fn started<'a>(
        &'a self,
        claim: &'a Claim,
        read: ReadGraph<'a>,
        (now, limit): (DateTime<Utc>, Option<TimeDelta>),
    ) -> Answer<'a, Kept> {
        Box::pin(async move {
            let mut change = self.change().await?;
            let kept = say_as_holder(&mut change, claim, (read, now), Signal::Begin).await?;
            if let Some(limit) = limit {
                set_deadline(&mut change, claim, now + limit).await?;
            }
            change.commit().await?;
            Ok(kept)
        })
    }

    fn release<'a>(
        &'a self,
        claim: &'a Claim,
        read: ReadGraph<'a>,
        now: DateTime<Utc>,
    ) -> Answer<'a, Kept> {
        Box::pin(async move {
            let mut change = self.change().await?;
            let kept = say_as_holder(&mut change, claim, (read, now), Signal::Release).await?;
            change.commit().await?;
            Ok(kept)
        })
    }

    fn renew<'a>(
        &'a self,
        claim: &'a Claim,
        (now, period): (DateTime<Utc>, TimeDelta),
    ) -> Answer<'a, DateTime<Utc>> {
        // One statement: it waits for a change of the same Lease, and then sees
        // whether that ended it.
        const RENEW: &str = "UPDATE leases \
            SET expires_at = CASE WHEN expires_at > $1 THEN expires_at ELSE $1 END \
            WHERE execution_id = $2 AND attempt = $3 AND host_id = $4 AND fencing = $5 \
            AND ended_at IS NULL AND expires_at > $6 RETURNING expires_at";
        Box::pin(async move {
            let until = (now + period).trunc_subsecs(6);
            let renewed: Option<DateTime<Utc>> = with_pool!(self, write, pool => {
                let renew = sqlx::query_scalar(RENEW).bind(until).bind(&claim.execution);
                let renew = renew.bind(claim.attempt).bind(&claim.host).bind(claim.fencing);
                renew.bind(now).fetch_optional(pool).await.map_err(StoreError::from)?
            });
            renewed.ok_or(Refusal::Conflict(NOT_HELD))
        })
    }

    fn report<'a>(
        &'a self,
        claim: &'a Claim,
        outcome: &'a Outcome,
        read: ReadGraph<'a>,
        now: DateTime<Utc>,
    ) -> Answer<'a, Reported> {
        Box::pin(async move {
            let mut change = self.change().await?;
            lock_one(&mut change, &claim.execution).await?;
            let reported = match is_held(&mut change, claim, now).await? {
                false => late(&mut change, claim, outcome).await?,
                true => {
                    let of = (claim.execution.as_str(), claim.attempt);
                    let signal = Signal::End(Box::new(outcome.clone()));
                    say(&mut change, of, read, signal).await?;
                    Reported::Accepted
                }
            };
            change.commit().await?;
            Ok(reported)
        })
    }

    fn end_lost<'a>(
        &'a self,
        lost: Lost<'a>,
        read: ReadGraph<'a>,
        now: DateTime<Utc>,
    ) -> Answer<'a, Ended> {
        Box::pin(async move {
            let mut all = Ended::default();
            for one in find_lost(self, lost, now).await? {
                match end_one(self, &one, (lost, now), read).await {
                    Ok(ended) => all.count += usize::from(ended),
                    Err(problem) => all.problems.push((one.0, problem)),
                }
            }
            Ok(all)
        })
    }
}
