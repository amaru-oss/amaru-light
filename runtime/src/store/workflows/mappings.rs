//! Which workflow a project gives its items: rows with a revision of their own.

use super::{from_name, lock, name_of};
use crate::{
    domain::{Mappings, Named, Refusal, Row},
    store::{Change, Database, StoreError, commands::in_change, database::with_pool},
};
use std::collections::{BTreeMap, BTreeSet};

/// The item, the label and the workflow.
type Stored = (String, Option<String>, String);

const REVISION: &str = "SELECT mappings_revision FROM projects WHERE id = $1";

/// Move the rows of a project that are at `expected` to the next revision, and
/// lock its row.
async fn next_revision(change: &mut Change, project: &str, expected: i64) -> Result<i64, Refusal> {
    const NEXT: &str = "UPDATE projects SET mappings_revision = mappings_revision + 1 \
        WHERE id = $1 AND mappings_revision = $2 RETURNING mappings_revision";
    let (next, current): (Option<i64>, Option<i64>) = in_change!(change, connection => {
        let next = sqlx::query_scalar(NEXT).bind(project).bind(expected);
        let next = next.fetch_optional(&mut *connection).await.map_err(StoreError::from)?;
        let current = sqlx::query_scalar(REVISION).bind(project);
        (next, current.fetch_optional(connection).await.map_err(StoreError::from)?)
    });
    let current = current.ok_or(Refusal::NotFound)?;
    next.ok_or(Refusal::Changed { current })
}

/// Refuse a row whose workflow cannot run its items.
async fn check(change: &mut Change, project: &str, rows: &[Row]) -> Result<(), Refusal> {
    let ids: BTreeSet<&str> = rows.iter().map(|row| row.workflow.as_str()).collect();
    let mut workflows = BTreeMap::new();
    // In one order for everyone, so that no two changes wait for each other.
    for id in ids {
        workflows.insert(id, lock(change, id).await?);
    }
    for (at, row) in rows.iter().enumerate() {
        let workflow = workflows
            .get(row.workflow.as_str())
            .and_then(Option::as_ref);
        let why = workflow.map_or(Some("there is no such workflow"), |workflow| {
            workflow.refuses(project, row.item)
        });
        if let Some(why) = why {
            return Err(Refusal::Unfit(Named::Row(at), why));
        }
    }
    Ok(())
}

async fn replace(change: &mut Change, project: &str, rows: &[Row]) -> Result<(), Refusal> {
    const CLEAR: &str = "DELETE FROM workflow_mappings WHERE project_id = $1";
    const ADD: &str = "INSERT INTO workflow_mappings \
        (project_id, position, item, label, workflow_id) VALUES ($1, $2, $3, $4, $5)";
    in_change!(change, connection => {
        let clear = sqlx::query(CLEAR).bind(project).execute(&mut *connection).await;
        clear.map_err(StoreError::from)?;
        for (position, row) in (0_i64..).zip(rows) {
            let add = sqlx::query(ADD).bind(project).bind(position).bind(name_of(row.item)?);
            let add = add.bind(&row.label).bind(&row.workflow);
            add.execute(&mut *connection).await.map_err(StoreError::from)?;
        }
    });
    Ok(())
}

impl Database {
    pub(super) async fn rows_of(&self, project: &str) -> Result<Mappings, Refusal> {
        const ROWS: &str = "SELECT item, label, workflow_id FROM workflow_mappings \
            WHERE project_id = $1 ORDER BY position";
        // The revision first: with rows that are newer than it, the caller's
        // change gets a conflict and undoes nothing.
        let (revision, rows): (Option<i64>, Vec<Stored>) = with_pool!(self, read, pool => {
            let revision = sqlx::query_scalar(REVISION).bind(project).fetch_optional(pool).await;
            let rows = sqlx::query_as(ROWS).bind(project).fetch_all(pool).await;
            (revision.map_err(StoreError::from)?, rows.map_err(StoreError::from)?)
        });
        let row = |(item, label, workflow)| {
            let item = from_name(item)?;
            Ok(Row {
                item,
                label,
                workflow,
            })
        };
        Ok(Mappings {
            revision: revision.ok_or(Refusal::NotFound)?,
            rows: rows.into_iter().map(row).collect::<Result<_, Refusal>>()?,
        })
    }

    pub(super) async fn set_rows(
        &self,
        project: &str,
        expected: i64,
        rows: &[Row],
    ) -> Result<Mappings, Refusal> {
        let mut change = self.change().await?;
        let revision = next_revision(&mut change, project, expected).await?;
        check(&mut change, project, rows).await?;
        replace(&mut change, project, rows).await?;
        change.commit().await?;
        Ok(Mappings {
            revision,
            rows: rows.to_vec(),
        })
    }
}
