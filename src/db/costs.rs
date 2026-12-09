//! Storage and queries for agent session costs.

use super::{Store, now};
use anyhow::Result;
use rusqlite::params;
use serde::Serialize;

/// The cost of one agent session (one turn).
#[derive(Clone, Debug, Default, Serialize)]
pub struct SessionCost {
    pub id: i64,
    pub ticket_id: Option<i64>,
    pub repo: String,
    pub runtime: String,
    pub agent_profile: Option<String>,
    pub model: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub turns: Option<u32>,
    pub duration_secs: u64,
    pub created_at: String,
}

/// What to record after one agent turn finishes.
#[derive(Clone, Debug, Default)]
pub struct RecordCost {
    pub ticket_id: Option<i64>,
    pub repo: String,
    pub runtime: String,
    pub agent_profile: Option<String>,
    pub model: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub turns: Option<u32>,
    pub duration_secs: u64,
}

/// Aggregated cost over a time range.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CostSummary {
    pub total_cost_usd: f64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cache_tokens: u64,
    pub total_turns: u64,
    pub total_duration_secs: u64,
    pub session_count: u64,
}

/// Breakdown by a grouping key (model, runtime, etc.).
#[derive(Clone, Debug, Serialize)]
pub struct CostBreakdown {
    pub key: String,
    #[serde(flatten)]
    pub summary: CostSummary,
}

impl Store {
    /// Record the cost of one agent session.
    pub fn record_cost(&self, cost: &RecordCost) -> Result<i64> {
        self.with(|c| {
            c.execute(
                "INSERT INTO session_costs
                 (ticket_id, repo, runtime, agent_profile, model,
                  input_tokens, output_tokens, cache_tokens, cost_usd,
                  turns, duration_secs, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    cost.ticket_id,
                    cost.repo,
                    cost.runtime,
                    cost.agent_profile,
                    cost.model,
                    cost.input_tokens.map(i64_of),
                    cost.output_tokens.map(i64_of),
                    cost.cache_tokens.map(i64_of),
                    cost.cost_usd,
                    cost.turns.map(i64::from),
                    i64_of(cost.duration_secs),
                    now(),
                ],
            )?;
            Ok(c.last_insert_rowid())
        })
    }

    /// All session costs for a ticket.
    pub fn ticket_costs(&self, ticket_id: i64) -> Result<Vec<SessionCost>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, ticket_id, repo, runtime, agent_profile, model,
                        input_tokens, output_tokens, cache_tokens, cost_usd,
                        turns, duration_secs, created_at
                 FROM session_costs WHERE ticket_id = ?1 ORDER BY id",
            )?;
            let rows = stmt.query_map([ticket_id], row_to_cost)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Total cost for a ticket across all its sessions.
    pub fn ticket_cost_summary(&self, ticket_id: i64) -> Result<CostSummary> {
        self.with(|c| {
            c.query_row(
                "SELECT coalesce(sum(cost_usd), 0),
                        coalesce(sum(input_tokens), 0),
                        coalesce(sum(output_tokens), 0),
                        coalesce(sum(cache_tokens), 0),
                        coalesce(sum(turns), 0),
                        coalesce(sum(duration_secs), 0),
                        count(*)
                 FROM session_costs WHERE ticket_id = ?1",
                [ticket_id],
                row_to_summary,
            )
            .map_err(Into::into)
        })
    }

    /// Cost breakdown for a project, grouped by model.
    pub fn project_costs_by_model(
        &self,
        repo: &str,
        since: Option<&str>,
    ) -> Result<Vec<CostBreakdown>> {
        self.grouped_costs(
            "coalesce(model, 'unknown')",
            "repo = ?1 COLLATE NOCASE AND (?2 IS NULL OR created_at >= ?2)",
            params![repo, since],
        )
    }

    /// Cost breakdown for a project, grouped by runtime.
    pub fn project_costs_by_runtime(
        &self,
        repo: &str,
        since: Option<&str>,
    ) -> Result<Vec<CostBreakdown>> {
        self.grouped_costs(
            "runtime",
            "repo = ?1 COLLATE NOCASE AND (?2 IS NULL OR created_at >= ?2)",
            params![repo, since],
        )
    }

    /// Overall costs, grouped by project.
    pub fn costs_by_project(&self, since: Option<&str>) -> Result<Vec<CostBreakdown>> {
        self.grouped_costs("repo", "?1 IS NULL OR created_at >= ?1", params![since])
    }

    fn grouped_costs(
        &self,
        group_expr: &str,
        filter: &str,
        args: impl rusqlite::Params,
    ) -> Result<Vec<CostBreakdown>> {
        let sql = format!(
            "SELECT {group_expr},
                    coalesce(sum(cost_usd), 0),
                    coalesce(sum(input_tokens), 0),
                    coalesce(sum(output_tokens), 0),
                    coalesce(sum(cache_tokens), 0),
                    coalesce(sum(turns), 0),
                    coalesce(sum(duration_secs), 0),
                    count(*)
             FROM session_costs WHERE {filter}
             GROUP BY {group_expr}
             ORDER BY coalesce(sum(cost_usd), 0) DESC"
        );
        self.with(|c| {
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(args, |r| {
                Ok(CostBreakdown {
                    key: r.get(0)?,
                    summary: row_to_summary_offset(r, 1)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// Clamp a u64 to i64 range for SQLite.
fn i64_of(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// Read a non-negative i64 as u64.
fn u64_of(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

fn u32_of(v: i32) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

fn row_to_cost(r: &rusqlite::Row<'_>) -> rusqlite::Result<SessionCost> {
    Ok(SessionCost {
        id: r.get(0)?,
        ticket_id: r.get(1)?,
        repo: r.get(2)?,
        runtime: r.get(3)?,
        agent_profile: r.get(4)?,
        model: r.get(5)?,
        input_tokens: r.get::<_, Option<i64>>(6)?.map(u64_of),
        output_tokens: r.get::<_, Option<i64>>(7)?.map(u64_of),
        cache_tokens: r.get::<_, Option<i64>>(8)?.map(u64_of),
        cost_usd: r.get(9)?,
        turns: r.get::<_, Option<i32>>(10)?.map(u32_of),
        duration_secs: u64_of(r.get::<_, i64>(11)?),
        created_at: r.get(12)?,
    })
}

fn row_to_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<CostSummary> {
    row_to_summary_offset(r, 0)
}

fn row_to_summary_offset(r: &rusqlite::Row<'_>, off: usize) -> rusqlite::Result<CostSummary> {
    Ok(CostSummary {
        total_cost_usd: r.get(off)?,
        total_input_tokens: u64_of(r.get::<_, i64>(off + 1)?),
        total_output_tokens: u64_of(r.get::<_, i64>(off + 2)?),
        total_cache_tokens: u64_of(r.get::<_, i64>(off + 3)?),
        total_turns: u64_of(r.get::<_, i64>(off + 4)?),
        total_duration_secs: u64_of(r.get::<_, i64>(off + 5)?),
        session_count: u64_of(r.get::<_, i64>(off + 6)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Store;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("state/amaru.db")).unwrap();
        (dir, store)
    }

    fn cost(repo: &str, runtime: &str, usd: f64, secs: u64) -> RecordCost {
        RecordCost {
            repo: repo.into(),
            runtime: runtime.into(),
            cost_usd: Some(usd),
            duration_secs: secs,
            ..RecordCost::default()
        }
    }

    fn seed_ticket(store: &Store) -> i64 {
        let ticket = store
            .claim("me/demo", 1, "T", crate::ticket::Origin::Manual)
            .unwrap()
            .unwrap();
        store
            .record_cost(&RecordCost {
                ticket_id: Some(ticket.id),
                input_tokens: Some(1000),
                output_tokens: Some(500),
                cache_tokens: Some(200),
                turns: Some(3),
                ..cost("me/demo", "claude", 0.05, 120)
            })
            .unwrap();
        store
            .record_cost(&RecordCost {
                ticket_id: Some(ticket.id),
                input_tokens: Some(2000),
                output_tokens: Some(800),
                turns: Some(5),
                ..cost("me/demo", "claude", 0.15, 300)
            })
            .unwrap();
        ticket.id
    }

    #[test]
    fn records_sessions_for_a_ticket() {
        let (_dir, store) = store();
        let id = seed_ticket(&store);
        let costs = store.ticket_costs(id).unwrap();
        assert_eq!(costs.len(), 2);
        assert_eq!(costs[0].runtime, "claude");
        assert_eq!(costs[0].input_tokens, Some(1000));
    }

    #[test]
    fn sums_a_ticket() {
        let (_dir, store) = store();
        let id = seed_ticket(&store);
        let s = store.ticket_cost_summary(id).unwrap();
        assert!((s.total_cost_usd - 0.20).abs() < 0.001);
        assert_eq!(s.total_input_tokens, 3000);
        assert_eq!(s.total_output_tokens, 1300);
        assert_eq!(s.total_turns, 8);
        assert_eq!(s.session_count, 2);
    }

    fn seed_projects(store: &Store) {
        store
            .record_cost(&RecordCost {
                model: Some("sonnet".into()),
                ..cost("me/a", "claude", 0.10, 60)
            })
            .unwrap();
        store
            .record_cost(&RecordCost {
                model: Some("gpt-4".into()),
                ..cost("me/a", "codex", 0.20, 90)
            })
            .unwrap();
        store
            .record_cost(&cost("me/b", "claude", 0.05, 30))
            .unwrap();
    }

    #[test]
    fn groups_by_project() {
        let (_dir, store) = store();
        seed_projects(&store);
        let by_project = store.costs_by_project(None).unwrap();
        assert_eq!(by_project.len(), 2);
        assert_eq!(by_project[0].key, "me/a");
    }

    #[test]
    fn groups_by_model_and_runtime() {
        let (_dir, store) = store();
        seed_projects(&store);
        assert_eq!(store.project_costs_by_model("me/a", None).unwrap().len(), 2);
        assert_eq!(
            store.project_costs_by_runtime("me/a", None).unwrap().len(),
            2
        );
    }

    #[test]
    fn standalone_cost_without_ticket() {
        let (_dir, store) = store();
        store
            .record_cost(&RecordCost {
                repo: "me/demo".into(),
                runtime: "claude".into(),
                duration_secs: 45,
                ..RecordCost::default()
            })
            .unwrap();
        let by_project = store.costs_by_project(None).unwrap();
        assert_eq!(by_project.len(), 1);
        assert_eq!(by_project[0].summary.session_count, 1);
    }
}
