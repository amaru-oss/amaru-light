//! Agent drivers.

use crate::{
    domain::{
        AgentDriver, AgentDrivers, Answer, Command, DriverSettings, Refusal, Render, same_revision,
    },
    store::{
        Begun, Change, Database, StoreError, as_limit,
        commands::{in_change, unused},
        database::with_pool,
        failed, random,
    },
};
use chrono::{DateTime, Utc};

const TAKEN: &str = "another agent driver has this name";
pub(super) const HAS_ACCOUNTS: &str = "this agent driver has accounts: delete them first";
pub(in crate::store) const BUSY: &str =
    "an operation runs for this agent driver: wait for its end, or cancel it";
pub(super) const IN_USE: &str = "a profile runs on this agent driver: give it another one first";
const ACCOUNTS: &str = "SELECT count(*) FROM accounts WHERE driver_id = $1";
const PROFILES: &str = "SELECT count(*) FROM profiles WHERE driver_id = $1";
const RUNNING: &str = "SELECT count(*) FROM operations WHERE subject = $1 AND state = 'running'";

type Row = (
    String,
    String,
    i64,
    String,
    String,
    DateTime<Utc>,
    DateTime<Utc>,
);

fn driver((id, name, revision, kind, settings, created_at, updated_at): Row) -> AgentDriver {
    AgentDriver {
        id,
        name,
        revision,
        kind,
        settings,
        created_at,
        updated_at,
    }
}

const GET: &str = "SELECT id, name, revision, kind, settings, created_at, updated_at \
    FROM agent_drivers WHERE id = $1";

/// Lock the row of a driver until the change ends; false when there is none.
pub(in crate::store) async fn lock(change: &mut Change, id: &str) -> Result<bool, StoreError> {
    const LOCK: &str = "UPDATE agent_drivers SET revision = revision WHERE id = $1";
    let found = in_change!(change, connection => {
        sqlx::query(LOCK).bind(id).execute(connection).await?.rows_affected()
    });
    Ok(found > 0)
}

/// Lock a driver that is at the revision `expected`, and read it.
async fn lock_at(change: &mut Change, id: &str, expected: i64) -> Result<AgentDriver, Refusal> {
    if !lock(change, id).await? {
        return Err(Refusal::NotFound);
    }
    let row: Row = in_change!(change, connection => {
        let get = sqlx::query_as(GET).bind(id).fetch_one(connection).await;
        get.map_err(StoreError::from)?
    });
    let found = driver(row);
    same_revision(expected, found.revision)?;
    Ok(found)
}

/// Add `driver`; false when its name is taken.
async fn add(change: &mut Change, driver: &AgentDriver) -> Result<bool, StoreError> {
    const ADD: &str = "INSERT INTO agent_drivers \
        (id, name, revision, kind, settings, created_at, updated_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING";
    let added = in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&driver.id).bind(&driver.name).bind(driver.revision);
        let add = add.bind(&driver.kind).bind(&driver.settings);
        let add = add.bind(driver.created_at).bind(driver.updated_at);
        add.execute(connection).await?.rows_affected()
    });
    Ok(added > 0)
}

impl AgentDrivers for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<AgentDriver>> {
        const LIST: &str = "SELECT id, name, revision, kind, settings, created_at, updated_at \
            FROM agent_drivers WHERE id > $1 ORDER BY id LIMIT $2";
        Box::pin(async move {
            let after = after.unwrap_or_default();
            let limit = as_limit(limit)?;
            let rows: Vec<Row> = with_pool!(self, read, pool => {
                let list = sqlx::query_as(LIST).bind(after).bind(limit);
                list.fetch_all(pool).await.map_err(StoreError::from)?
            });
            Ok(rows.into_iter().map(driver).collect())
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, AgentDriver> {
        Box::pin(async move {
            let row: Option<Row> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
                get.map_err(StoreError::from)?
            });
            row.map(driver).ok_or(Refusal::NotFound)
        })
    }

    fn create<'a>(
        &'a self,
        command: Command,
        name: &'a str,
        settings: DriverSettings<'a>,
        answer: Render<'a, AgentDriver>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let now = Utc::now();
            let driver = AgentDriver {
                id: random::id(now).map_err(failed)?,
                name: name.to_owned(),
                revision: 1,
                kind: settings.kind.to_owned(),
                settings: settings.json.to_owned(),
                created_at: now,
                updated_at: now,
            };
            if !add(work.change(), &driver).await? {
                return Err(Refusal::Conflict(TAKEN));
            }
            work.finish(answer(driver)?).await
        })
    }

    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        settings: DriverSettings<'a>,
    ) -> Answer<'a, AgentDriver> {
        const SET: &str = "UPDATE agent_drivers SET kind = $1, settings = $2, revision = $3, \
            updated_at = $4 WHERE id = $5";
        Box::pin(async move {
            let mut change = self.change().await?;
            let mut driver = lock_at(&mut change, id, expected).await?;
            if driver.kind != settings.kind {
                // They are signed in to the CLI that it was.
                unused(&mut change, id, ACCOUNTS, HAS_ACCOUNTS).await?;
                // Their model is one of that CLI.
                unused(&mut change, id, PROFILES, IN_USE).await?;
            }
            settings.kind.clone_into(&mut driver.kind);
            settings.json.clone_into(&mut driver.settings);
            driver.revision += 1;
            driver.updated_at = Utc::now();
            in_change!(&mut change, connection => {
                let set = sqlx::query(SET).bind(&driver.kind).bind(&driver.settings);
                let set = set.bind(driver.revision).bind(driver.updated_at).bind(id);
                set.execute(connection).await.map_err(StoreError::from)?;
            });
            change.commit().await?;
            Ok(driver)
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        const DELETE: &str = "DELETE FROM agent_drivers WHERE id = $1";
        Box::pin(async move {
            let mut change = self.change().await?;
            lock_at(&mut change, id, expected).await?;
            unused(&mut change, id, ACCOUNTS, HAS_ACCOUNTS).await?;
            unused(&mut change, id, PROFILES, IN_USE).await?;
            unused(&mut change, id, RUNNING, BUSY).await?;
            in_change!(&mut change, connection => {
                let delete = sqlx::query(DELETE).bind(id).execute(connection).await;
                delete.map_err(StoreError::from)?;
            });
            Ok(change.commit().await?)
        })
    }
}
