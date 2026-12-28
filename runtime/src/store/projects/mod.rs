//! Projects and the policy. A change names the revision that the caller read,
//! and one statement checks it, so of two changes one gets a conflict.

#[cfg(test)]
mod tests;

use super::{
    Begun, Change, Database, StoreError, commands::in_change, database::with_pool, failed, random,
};
use crate::domain::{Answer, Command, Policy, Project, Projects, Refusal, Render};
use anyhow::Result;
use chrono::{DateTime, Utc};

const TAKEN: &str = "this repository has a project already";
const HAS_WORKFLOWS: &str = "this project has workflows of its own: delete them first";

type Row = (String, String, i64, String, DateTime<Utc>, DateTime<Utc>);

fn project((id, repository, revision, settings, created_at, updated_at): Row) -> Project {
    Project {
        id,
        repository,
        revision,
        settings,
        created_at,
        updated_at,
    }
}

impl Database {
    async fn projects(&self, after: &str, limit: usize) -> Result<Vec<Project>> {
        const LIST: &str = "SELECT id, repository, revision, settings, created_at, updated_at \
            FROM projects WHERE id > $1 ORDER BY id LIMIT $2";
        let limit = i64::try_from(limit)?;
        let rows: Vec<Row> = with_pool!(self, read, pool => {
            let list = sqlx::query_as(LIST).bind(after).bind(limit);
            list.fetch_all(pool).await.map_err(StoreError::from)?
        });
        Ok(rows.into_iter().map(project).collect())
    }

    async fn project(&self, id: &str) -> Result<Option<Project>> {
        const GET: &str = "SELECT id, repository, revision, settings, created_at, updated_at \
            FROM projects WHERE id = $1";
        let row: Option<Row> = with_pool!(self, read, pool => {
            let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
            get.map_err(StoreError::from)?
        });
        Ok(row.map(project))
    }

    /// The project with these settings; `None` when none is at the revision
    /// `expected`.
    async fn set_settings(
        &self,
        id: &str,
        expected: i64,
        settings: &str,
    ) -> Result<Option<Project>> {
        const SET: &str = "UPDATE projects SET settings = $1, revision = revision + 1, \
            updated_at = $2 WHERE id = $3 AND revision = $4 \
            RETURNING id, repository, revision, settings, created_at, updated_at";
        let row: Option<Row> = with_pool!(self, write, pool => {
            let set = sqlx::query_as(SET).bind(settings).bind(Utc::now());
            let set = set.bind(id).bind(expected).fetch_optional(pool).await;
            set.map_err(StoreError::from)?
        });
        Ok(row.map(project))
    }

    async fn delete_project(&self, id: &str, expected: i64) -> Result<bool> {
        const DELETE: &str = "DELETE FROM projects WHERE id = $1 AND revision = $2 \
            AND NOT EXISTS (SELECT 1 FROM workflows WHERE project_id = $1)";
        let deleted = with_pool!(self, write, pool => {
            let delete = sqlx::query(DELETE).bind(id).bind(expected).execute(pool).await;
            delete.map_err(StoreError::from)?.rows_affected()
        });
        Ok(deleted > 0)
    }

    /// Why a change of a project at the revision `expected` changed nothing.
    async fn not_at(&self, id: &str) -> Refusal {
        match self.project(id).await {
            Ok(Some(project)) => Refusal::Changed {
                current: project.revision,
            },
            Ok(None) => Refusal::NotFound,
            Err(error) => failed(error),
        }
    }

    async fn read_policy(&self) -> Result<Policy> {
        const GET: &str = "SELECT revision, policy FROM policy";
        let (revision, values) = with_pool!(self, read, pool => {
            sqlx::query_as(GET).fetch_one(pool).await.map_err(StoreError::from)?
        });
        Ok(Policy { revision, values })
    }

    async fn write_policy(&self, expected: i64, values: &str) -> Result<Option<Policy>> {
        const SET: &str = "UPDATE policy SET policy = $1, revision = revision + 1, \
            updated_at = $2 WHERE revision = $3 RETURNING revision, policy";
        let row: Option<(i64, String)> = with_pool!(self, write, pool => {
            let set = sqlx::query_as(SET).bind(values).bind(Utc::now()).bind(expected);
            set.fetch_optional(pool).await.map_err(StoreError::from)?
        });
        Ok(row.map(|(revision, values)| Policy { revision, values }))
    }
}

/// Add `project`; false when its repository has one.
async fn add(change: &mut Change, project: &Project) -> Result<bool, StoreError> {
    const ADD: &str = "INSERT INTO projects \
        (id, repository, revision, settings, created_at, updated_at) \
        VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING";
    let added = in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&project.id).bind(&project.repository);
        let add = add.bind(project.revision).bind(&project.settings);
        let add = add.bind(project.created_at).bind(project.updated_at);
        add.execute(connection).await?.rows_affected()
    });
    Ok(added > 0)
}

impl Projects for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Project>> {
        let after = after.unwrap_or_default();
        Box::pin(async move { self.projects(after, limit).await.map_err(failed) })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Project> {
        Box::pin(async move {
            let found = self.project(id).await.map_err(failed)?;
            found.ok_or(Refusal::NotFound)
        })
    }

    fn create<'a>(
        &'a self,
        command: Command,
        repository: &'a str,
        settings: &'a str,
        answer: Render<'a, Project>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let now = Utc::now();
            let project = Project {
                id: random::id(now).map_err(failed)?,
                repository: repository.to_owned(),
                revision: 1,
                settings: settings.to_owned(),
                created_at: now,
                updated_at: now,
            };
            if !add(work.change(), &project).await? {
                return Err(Refusal::Conflict(TAKEN));
            }
            work.finish(answer(project)?).await
        })
    }

    fn update<'a>(&'a self, id: &'a str, expected: i64, settings: &'a str) -> Answer<'a, Project> {
        Box::pin(async move {
            match self.set_settings(id, expected, settings).await {
                Ok(Some(project)) => Ok(project),
                Ok(None) => Err(self.not_at(id).await),
                Err(error) => Err(failed(error)),
            }
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        Box::pin(async move {
            if self.delete_project(id, expected).await.map_err(failed)? {
                return Ok(());
            }
            Err(match self.not_at(id).await {
                Refusal::Changed { current } if current == expected => {
                    Refusal::Conflict(HAS_WORKFLOWS)
                }
                other => other,
            })
        })
    }

    fn policy(&self) -> Answer<'_, Policy> {
        Box::pin(async move { self.read_policy().await.map_err(failed) })
    }

    fn set_policy<'a>(&'a self, expected: i64, values: &'a str) -> Answer<'a, Policy> {
        Box::pin(async move {
            if let Some(policy) = self.write_policy(expected, values).await.map_err(failed)? {
                return Ok(policy);
            }
            let current = self.policy().await?.revision;
            Err(Refusal::Changed { current })
        })
    }
}
