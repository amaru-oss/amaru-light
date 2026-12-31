//! What [`crate::insights`] counts: the tickets that moved in a period with
//! their moves, and what their sessions cost.

use super::{Store, decode};
use crate::ticket::Ticket;
use anyhow::Result;
use rusqlite::{Row, params};
use std::collections::BTreeMap;

/// An event that says where a ticket's time went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub at: String,
    /// One of the kinds that [`Store::moved`] reads.
    pub kind: String,
    pub from: Option<String>,
    pub to: Option<String>,
    /// Why the ticket stopped; not in the events of older versions.
    pub reason: Option<String>,
}

/// A ticket and its moves, the oldest first.
#[derive(Clone, Debug)]
pub struct History {
    pub ticket: Ticket,
    pub created_at: String,
    pub moves: Vec<Move>,
}

/// What one agent cost: a profile, or a runtime without one, on a model.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentCost {
    /// `None` for a bare runtime and for a profile that is gone.
    pub profile: Option<String>,
    pub runtime: String,
    pub model: Option<String>,
    pub usd: f64,
    pub sessions: usize,
    /// Sessions whose CLI does not say what they cost.
    pub unpriced: usize,
}

/// Keeps the sessions of one project (`?1`; all when NULL) from `?2` to
/// before `?3`.
const IN_PERIOD: &str = "(?1 IS NULL OR s.repo = ?1 COLLATE NOCASE)
                         AND s.created_at >= ?2 AND s.created_at < ?3";

/// A period, from its start to before its end, as events write their times.
#[derive(Clone, Copy, Debug)]
pub struct Span<'a> {
    pub repo: Option<&'a str>,
    pub from: &'a str,
    pub to: &'a str,
}

fn a_move(r: &Row<'_>) -> rusqlite::Result<(i64, Move)> {
    let moved = Move {
        at: r.get(1)?,
        kind: r.get(2)?,
        from: r.get(3)?,
        to: r.get(4)?,
        reason: r.get(5)?,
    };
    Ok((r.get(0)?, moved))
}

fn agent_cost(r: &Row<'_>) -> rusqlite::Result<AgentCost> {
    Ok(AgentCost {
        profile: r.get(0)?,
        runtime: r.get(1)?,
        model: r.get(2)?,
        usd: r.get(3)?,
        sessions: r.get(4)?,
        unpriced: r.get(5)?,
    })
}

impl Store {
    /// The tickets that changed state in the period, each with all its moves.
    pub fn moved(&self, span: Span<'_>) -> Result<Vec<History>> {
        let moves = self.moves(span)?;
        let ids = serde_json::to_string(&moves.keys().collect::<Vec<_>>())?;
        let rows: Vec<(i64, String, i64, String)> = self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, data, version, created_at FROM tickets
                 WHERE id IN (SELECT value FROM json_each(?1)) ORDER BY id",
            )?;
            let rows =
                stmt.query_map([ids], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?;
        let mut moves = moves;
        rows.into_iter()
            .map(|(id, data, version, created_at)| {
                Ok(History {
                    ticket: decode(&data, version)?,
                    created_at,
                    moves: moves.remove(&id).unwrap_or_default(),
                })
            })
            .collect()
    }

    /// All moves of the tickets that changed state in the period, by ticket.
    fn moves(&self, span: Span<'_>) -> Result<BTreeMap<i64, Vec<Move>>> {
        let sql = "SELECT e.ticket_id, e.at, e.kind, json_extract(e.payload, '$.from'),
                          json_extract(e.payload, '$.to'), json_extract(e.payload, '$.reason')
                   FROM events e
                   WHERE e.ticket_id IN (
                       SELECT m.ticket_id FROM events m JOIN tickets t ON t.id = m.ticket_id
                       WHERE m.kind IN ('STATE', 'UNBLOCKED', 'PUBLISH', 'CANCELLED')
                         AND m.at >= ?2 AND m.at < ?3
                         AND (?1 IS NULL OR t.repo = ?1 COLLATE NOCASE))
                     AND e.kind IN ('STATE', 'UNBLOCKED', 'PUBLISH', 'CANCELLED', 'REOPENED',
                                    'GUIDANCE', 'RETRIED', 'SKIP_CHECKS', 'CHECK_FAILED')
                   ORDER BY e.id";
        self.with(|c| {
            let mut stmt = c.prepare(sql)?;
            let mut moves: BTreeMap<i64, Vec<Move>> = BTreeMap::new();
            for row in stmt.query_map(params![span.repo, span.from, span.to], a_move)? {
                let (ticket, moved) = row?;
                moves.entry(ticket).or_default().push(moved);
            }
            Ok(moves)
        })
    }

    /// What each agent cost in the period, the costliest first.
    pub fn agent_costs(&self, span: Span<'_>) -> Result<Vec<AgentCost>> {
        let sql = format!(
            "SELECT p.name, s.runtime, s.model, coalesce(sum(s.cost_usd), 0) AS usd, count(*),
                    count(*) - count(s.cost_usd)
             FROM session_costs s
             LEFT JOIN profiles p ON p.id = CASE WHEN s.agent_profile LIKE 'profile:%'
                 THEN substr(s.agent_profile, 9) ELSE s.agent_profile END
             WHERE {IN_PERIOD}
             GROUP BY s.agent_profile, s.runtime, s.model
             ORDER BY usd DESC, count(*) DESC"
        );
        self.with(|c| {
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(params![span.repo, span.from, span.to], agent_cost)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The tickets that cost most in the period, with what they cost then.
    pub fn costliest(&self, span: Span<'_>, limit: usize) -> Result<Vec<(i64, f64)>> {
        let sql = format!(
            "SELECT s.ticket_id, sum(s.cost_usd) AS usd FROM session_costs s
             WHERE {IN_PERIOD} AND s.ticket_id IS NOT NULL
             GROUP BY s.ticket_id HAVING usd > 0 ORDER BY usd DESC LIMIT ?4"
        );
        self.with(|c| {
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(params![span.repo, span.from, span.to, limit], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}
