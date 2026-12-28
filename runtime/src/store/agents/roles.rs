//! Roles, and the resources that each names.

use super::resources;
use crate::{
    domain::{Answer, Command, Named, Refusal, Render, Role, RoleText, Roles, same_revision},
    store::{
        Begun, Change, Database, StoreError, as_limit,
        commands::{in_change, unused},
        database::with_pool,
        failed, random,
    },
};
use chrono::{DateTime, Utc};
use std::collections::BTreeSet;

pub(super) const BUILT_IN: &str = "this role comes with Amaru Runtime and stays: you can change it";
pub(super) const IN_USE: &str = "a profile has this role: give it another one first";

type Row = (String, bool, i64, String, DateTime<Utc>, DateTime<Utc>);

fn role((id, builtin, revision, text, created_at, updated_at): Row) -> Role {
    Role {
        id,
        builtin,
        revision,
        text,
        created_at,
        updated_at,
    }
}

const GET: &str =
    "SELECT id, builtin, revision, role, created_at, updated_at FROM roles WHERE id = $1";

/// Lock the row of a role until the change ends; false when there is none.
pub(super) async fn lock(change: &mut Change, id: &str) -> Result<bool, StoreError> {
    const LOCK: &str = "UPDATE roles SET revision = revision WHERE id = $1";
    let found = in_change!(change, connection => {
        sqlx::query(LOCK).bind(id).execute(connection).await?.rows_affected()
    });
    Ok(found > 0)
}

/// Lock a role that is at the revision `expected`, and read it.
async fn lock_at(change: &mut Change, id: &str, expected: i64) -> Result<Role, Refusal> {
    lock(change, id).await?;
    let row: Option<Row> = in_change!(change, connection => {
        let get = sqlx::query_as(GET).bind(id).fetch_optional(connection).await;
        get.map_err(StoreError::from)?
    });
    let found = row.map(role).ok_or(Refusal::NotFound)?;
    same_revision(expected, found.revision)?;
    Ok(found)
}

/// Make `resources` the ones that a role names.
async fn link(change: &mut Change, id: &str, resources: &[String]) -> Result<(), Refusal> {
    const CLEAR: &str = "DELETE FROM role_resources WHERE role_id = $1";
    const ADD: &str = "INSERT INTO role_resources (role_id, resource_id) VALUES ($1, $2)";
    // In one order for everyone, so that no two changes wait for each other.
    for resource in resources.iter().collect::<BTreeSet<_>>() {
        if !resources::lock(change, resource).await? {
            let at = resources.iter().position(|one| one == resource);
            let named = Named::Resource(at.unwrap_or_default());
            return Err(Refusal::Unfit(named, "there is no such resource"));
        }
    }
    in_change!(change, connection => {
        let clear = sqlx::query(CLEAR).bind(id).execute(&mut *connection).await;
        clear.map_err(StoreError::from)?;
        for resource in resources {
            let add = sqlx::query(ADD).bind(id).bind(resource);
            add.execute(&mut *connection).await.map_err(StoreError::from)?;
        }
    });
    Ok(())
}

async fn add(change: &mut Change, role: &Role) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO roles \
        (id, builtin, revision, role, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6)";
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&role.id).bind(role.builtin).bind(role.revision);
        let add = add.bind(&role.text).bind(role.created_at).bind(role.updated_at);
        add.execute(connection).await?;
    });
    Ok(())
}

impl Roles for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Role>> {
        const LIST: &str = "SELECT id, builtin, revision, role, created_at, updated_at \
            FROM roles WHERE id > $1 ORDER BY id LIMIT $2";
        Box::pin(async move {
            let after = after.unwrap_or_default();
            let limit = as_limit(limit)?;
            let rows: Vec<Row> = with_pool!(self, read, pool => {
                let list = sqlx::query_as(LIST).bind(after).bind(limit);
                list.fetch_all(pool).await.map_err(StoreError::from)?
            });
            Ok(rows.into_iter().map(role).collect())
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Role> {
        Box::pin(async move {
            let row: Option<Row> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
                get.map_err(StoreError::from)?
            });
            row.map(role).ok_or(Refusal::NotFound)
        })
    }

    fn create<'a>(
        &'a self,
        command: Command,
        text: RoleText<'a>,
        answer: Render<'a, Role>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let now = Utc::now();
            let role = Role {
                id: random::id(now).map_err(failed)?,
                builtin: false,
                revision: 1,
                text: text.json.to_owned(),
                created_at: now,
                updated_at: now,
            };
            add(work.change(), &role).await?;
            link(work.change(), &role.id, text.resources).await?;
            work.finish(answer(role)?).await
        })
    }

    fn update<'a>(&'a self, id: &'a str, expected: i64, text: RoleText<'a>) -> Answer<'a, Role> {
        const SET: &str =
            "UPDATE roles SET role = $1, revision = $2, updated_at = $3 WHERE id = $4";
        Box::pin(async move {
            let mut change = self.change().await?;
            let mut role = lock_at(&mut change, id, expected).await?;
            link(&mut change, id, text.resources).await?;
            text.json.clone_into(&mut role.text);
            role.revision += 1;
            role.updated_at = Utc::now();
            in_change!(&mut change, connection => {
                let set = sqlx::query(SET).bind(&role.text).bind(role.revision);
                let set = set.bind(role.updated_at).bind(id).execute(connection).await;
                set.map_err(StoreError::from)?;
            });
            change.commit().await?;
            Ok(role)
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        const PROFILES: &str = "SELECT count(*) FROM profiles WHERE role_id = $1";
        const DELETE: &str = "DELETE FROM roles WHERE id = $1";
        Box::pin(async move {
            let mut change = self.change().await?;
            if lock_at(&mut change, id, expected).await?.builtin {
                return Err(Refusal::Conflict(BUILT_IN));
            }
            unused(&mut change, id, PROFILES, IN_USE).await?;
            in_change!(&mut change, connection => {
                let delete = sqlx::query(DELETE).bind(id).execute(connection).await;
                delete.map_err(StoreError::from)?;
            });
            Ok(change.commit().await?)
        })
    }
}
