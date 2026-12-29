//! Who may work on an attempt. A Host gets one with a Lease, and only the Host
//! with the current Lease can say how it went. It is the same for this machine
//! and for a remote one.

use super::{Answer, Kept, ReadGraph, Refusal};
use amaru_workflow::plan::Outcome;
use chrono::{DateTime, TimeDelta, Utc};

/// The right to work on an attempt until `expires_at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub id: String,
    pub claim: Claim,
    pub expires_at: DateTime<Utc>,
}

/// What a Host says it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub execution: String,
    /// The number of the attempt in the Execution.
    pub attempt: i64,
    pub host: String,
    /// Rises with each Lease of the Step.
    pub fencing: i64,
}

/// What became of a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reported {
    Accepted,
    /// It is the one that was accepted before.
    Again,
    /// The Host does not hold the attempt any more. This was recorded, and
    /// changed nothing.
    Stale,
}

/// Which Leases end without a word from their Host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost<'a> {
    /// Those that were not renewed in time.
    Expired,
    /// Those of an attempt that takes longer than it may.
    Overdue,
    /// All of this Host: it is gone, and its processes with it.
    Host(&'a str),
}

/// What became of the Leases that were lost.
#[derive(Debug, Default)]
pub struct Ended {
    pub count: usize,
    /// The Executions whose Lease is still there, and why.
    pub problems: Vec<(String, Refusal)>,
}

/// Keeps the Leases. Each change of one is kept together with the change of the
/// Execution that it causes. Every call gets the time, as `now`.
pub trait Leases: Send + Sync {
    /// The id of this machine, which is made on the first call.
    fn embedded_host(&self) -> Answer<'_, String>;
    /// Give a queued attempt, by its Execution and its number, to `host`, from
    /// a time and for a while.
    fn lease<'a>(
        &'a self,
        of: (&'a str, i64),
        host: &'a str,
        read: ReadGraph<'a>,
        until: (DateTime<Utc>, TimeDelta),
    ) -> Answer<'a, Lease>;
    /// The Host starts to work. It has to be done within the limit, if there is
    /// one, however often it renews.
    fn started<'a>(
        &'a self,
        claim: &'a Claim,
        read: ReadGraph<'a>,
        until: (DateTime<Utc>, Option<TimeDelta>),
    ) -> Answer<'a, Kept>;
    /// The Host gives it back, and did not start.
    fn release<'a>(
        &'a self,
        claim: &'a Claim,
        read: ReadGraph<'a>,
        now: DateTime<Utc>,
    ) -> Answer<'a, Kept>;
    /// Go on, from a time and for a while. Returns when the Lease ends, which is never
    /// earlier than before.
    fn renew<'a>(
        &'a self,
        claim: &'a Claim,
        until: (DateTime<Utc>, TimeDelta),
    ) -> Answer<'a, DateTime<Utc>>;
    fn report<'a>(
        &'a self,
        claim: &'a Claim,
        outcome: &'a Outcome,
        read: ReadGraph<'a>,
        now: DateTime<Utc>,
    ) -> Answer<'a, Reported>;
    /// End the Leases of `lost`. An attempt that did not
    /// start goes back to wait for a Host. One that ran is interrupted, as nobody
    /// knows how far it came, or timed out when it is overdue. One that fails does
    /// not keep the others.
    fn end_lost<'a>(
        &'a self,
        lost: Lost<'a>,
        read: ReadGraph<'a>,
        now: DateTime<Utc>,
    ) -> Answer<'a, Ended>;
}
