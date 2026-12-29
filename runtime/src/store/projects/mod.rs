//! Projects and the policy. A change names the revision that the caller read, so
//! of two changes one gets a conflict.

mod profiles;
#[cfg(test)]
pub(super) mod tests;

use super::{
    Begun, Change, Database, StoreError,
    commands::{in_change, unused},
    database::with_pool,
    failed, random,
};
use crate::domain::{
    Answer, Command, Policy, Project, ProjectText, Projects, Refusal, Render, same_revision,
};
use anyhow::Result;
use chrono::{DateTime, Utc};
pub(super) use profiles::{is_account_elsewhere, is_profile_elsewhere};

const TAKEN: &str = "this repository has a project already";
pub(super) const HAS_WORKFLOWS: &str = "this project has workflows of its own: delete them first";

pub(super) const HAS_ACCOUNTS: &str =
    "an account is only for some projects, and this is one: change the account first";

pub(super) const HAS_WORK: &str = "work of this project is not finished: cancel it first";

pub(super) const HAS_PROFILES: &str =
    "a profile chooses a resource for this project: change the profile first";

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
async fn add(
    change: &mut Change,
    project: &Project,
    own_accounts: bool,
) -> Result<bool, StoreError> {
    const ADD: &str = "INSERT INTO projects \
        (id, repository, revision, settings, created_at, updated_at, own_accounts) \
        VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING";
    let added = in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&project.id).bind(&project.repository);
        let add = add.bind(project.revision).bind(&project.settings);
        let add = add.bind(project.created_at).bind(project.updated_at).bind(own_accounts);
        add.execute(connection).await?.rows_affected()
    });
    Ok(added > 0)
}

/// Lock the row of a project until the change ends. Returns its revision.
///
/// What a later statement sees then holds: a workflow is made for the project
/// only under the same lock.
pub(super) async fn lock(change: &mut Change, id: &str) -> Result<Option<i64>, StoreError> {
    const LOCK: &str = "UPDATE projects SET revision = revision WHERE id = $1 RETURNING revision";
    Ok(in_change!(change, connection => {
        sqlx::query_scalar(LOCK).bind(id).fetch_optional(connection).await?
    }))
}

async fn set(change: &mut Change, id: &str, text: ProjectText<'_>) -> Result<Project, StoreError> {
    const SET: &str = "UPDATE projects SET settings = $1, own_accounts = $2, \
        revision = revision + 1, updated_at = $3 WHERE id = $4 \
        RETURNING id, repository, revision, settings, created_at, updated_at";
    let row: Row = in_change!(change, connection => {
        let set = sqlx::query_as(SET).bind(text.json).bind(text.own_accounts);
        set.bind(Utc::now()).bind(id).fetch_one(connection).await?
    });
    Ok(project(row))
}

async fn delete_locked(change: &mut Change, id: &str) -> Result<(), Refusal> {
    const OWN: &str = "SELECT count(*) FROM workflows WHERE project_id = $1";
    const ACCOUNTS: &str = "SELECT count(*) FROM account_projects WHERE project_id = $1";
    const PROFILES: &str = "SELECT count(*) FROM profile_projects WHERE project_id = $1";
    const WORK: &str = "SELECT count(*) FROM executions WHERE project_id = $1 \
        AND state IN ('queued', 'running', 'waiting')";
    const DELETE: &str = "DELETE FROM projects WHERE id = $1";
    unused(change, id, OWN, HAS_WORKFLOWS).await?;
    unused(change, id, ACCOUNTS, HAS_ACCOUNTS).await?;
    unused(change, id, PROFILES, HAS_PROFILES).await?;
    unused(change, id, WORK, HAS_WORK).await?;
    in_change!(change, connection => {
        let delete = sqlx::query(DELETE).bind(id).execute(connection).await;
        delete.map_err(StoreError::from)?;
    });
    Ok(())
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
        text: ProjectText<'a>,
        answer: Render<'a, Project>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            profiles::lock(work.change(), text.profiles).await?;
            let now = Utc::now();
            let project = Project {
                id: random::id(now).map_err(failed)?,
                repository: repository.to_owned(),
                revision: 1,
                settings: text.json.to_owned(),
                created_at: now,
                updated_at: now,
            };
            if !add(work.change(), &project, text.own_accounts).await? {
                return Err(Refusal::Conflict(TAKEN));
            }
            profiles::link(work.change(), &project.id, text.profiles).await?;
            work.finish(answer(project)?).await
        })
    }

    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        text: ProjectText<'a>,
    ) -> Answer<'a, Project> {
        Box::pin(async move {
            let mut change = self.change().await?;
            profiles::lock(&mut change, text.profiles).await?;
            let revision = lock(&mut change, id).await?.ok_or(Refusal::NotFound)?;
            same_revision(expected, revision)?;
            let project = set(&mut change, id, text).await?;
            profiles::link(&mut change, id, text.profiles).await?;
            change.commit().await?;
            Ok(project)
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        Box::pin(async move {
            let mut change = self.change().await?;
            let revision = lock(&mut change, id).await?.ok_or(Refusal::NotFound)?;
            same_revision(expected, revision)?;
            delete_locked(&mut change, id).await?;
            Ok(change.commit().await?)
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
