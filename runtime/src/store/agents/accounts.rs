//! Accounts, and the projects that each is for.

use super::drivers;
use crate::{
    domain::{
        Account, AccountEdit, Accounts, Answer, Command, Named, NewAccount, Refusal, Render,
        same_revision,
    },
    store::{
        Begun, Change, Database, StoreError, as_limit, commands::in_change, database::with_pool,
        failed, projects, random,
    },
};
use chrono::{DateTime, Utc};
use std::collections::BTreeSet;

type Row = (
    String,
    String,
    String,
    String,
    i64,
    DateTime<Utc>,
    DateTime<Utc>,
);

fn account(row: Row, projects: Vec<String>) -> Account {
    let (id, driver, name, method, revision, created_at, updated_at) = row;
    Account {
        id,
        driver,
        name,
        method,
        projects,
        revision,
        created_at,
        updated_at,
    }
}

const GET: &str = "SELECT id, driver_id, name, method, revision, created_at, updated_at \
    FROM accounts WHERE id = $1";
const PROJECTS: &str =
    "SELECT project_id FROM account_projects WHERE account_id = $1 ORDER BY project_id";

/// Lock an account that is at the revision `expected`, and read it.
async fn lock_at(change: &mut Change, id: &str, expected: i64) -> Result<Account, Refusal> {
    const LOCK: &str = "UPDATE accounts SET revision = revision WHERE id = $1";
    let row: Option<(Row, Vec<String>)> = in_change!(change, connection => {
        let locked = sqlx::query(LOCK).bind(id).execute(&mut *connection).await;
        locked.map_err(StoreError::from)?;
        let row = sqlx::query_as(GET).bind(id).fetch_optional(&mut *connection).await;
        let projects = sqlx::query_scalar(PROJECTS).bind(id).fetch_all(connection).await;
        let projects = projects.map_err(StoreError::from)?;
        row.map_err(StoreError::from)?.map(|row| (row, projects))
    });
    let (row, projects) = row.ok_or(Refusal::NotFound)?;
    let found = account(row, projects);
    same_revision(expected, found.revision)?;
    Ok(found)
}

/// Make `projects` the only ones that an account is for. Returns them as they
/// are read.
async fn limit_to(
    change: &mut Change,
    id: &str,
    projects: &[String],
) -> Result<Vec<String>, Refusal> {
    const CLEAR: &str = "DELETE FROM account_projects WHERE account_id = $1";
    const ADD: &str = "INSERT INTO account_projects (account_id, project_id) VALUES ($1, $2)";
    // In one order for everyone, so that no two changes wait for each other.
    let sorted: BTreeSet<_> = projects.iter().cloned().collect();
    for project in &sorted {
        if projects::lock(change, project).await?.is_none() {
            let at = projects.iter().position(|one| one == project);
            let named = Named::OnlyProject(at.unwrap_or_default());
            return Err(Refusal::Unfit(named, "there is no such project"));
        }
    }
    in_change!(change, connection => {
        let clear = sqlx::query(CLEAR).bind(id).execute(&mut *connection).await;
        clear.map_err(StoreError::from)?;
        for project in &sorted {
            let add = sqlx::query(ADD).bind(id).bind(project);
            add.execute(&mut *connection).await.map_err(StoreError::from)?;
        }
    });
    Ok(sorted.into_iter().collect())
}

async fn add(change: &mut Change, account: &Account) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO accounts \
        (id, driver_id, name, method, revision, created_at, updated_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7)";
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&account.id).bind(&account.driver).bind(&account.name);
        let add = add.bind(&account.method).bind(account.revision);
        add.bind(account.created_at).bind(account.updated_at).execute(connection).await?;
    });
    Ok(())
}

async fn make(change: &mut Change, new: NewAccount<'_>) -> Result<Account, Refusal> {
    if !drivers::lock(change, new.driver).await? {
        let why = "there is no such agent driver";
        return Err(Refusal::Unfit(Named::Driver, why));
    }
    let now = Utc::now();
    let mut account = Account {
        id: random::id(now).map_err(failed)?,
        driver: new.driver.to_owned(),
        name: new.name.to_owned(),
        method: new.method.to_owned(),
        projects: Vec::new(),
        revision: 1,
        created_at: now,
        updated_at: now,
    };
    add(change, &account).await?;
    account.projects = limit_to(change, &account.id, new.projects).await?;
    Ok(account)
}

impl Database {
    async fn with_projects(&self, row: Row) -> Result<Account, StoreError> {
        let projects = with_pool!(self, read, pool => {
            sqlx::query_scalar(PROJECTS).bind(&row.0).fetch_all(pool).await?
        });
        Ok(account(row, projects))
    }
}

impl Accounts for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Account>> {
        const LIST: &str = "SELECT id, driver_id, name, method, revision, created_at, updated_at \
            FROM accounts WHERE id > $1 ORDER BY id LIMIT $2";
        Box::pin(async move {
            let after = after.unwrap_or_default();
            let limit = as_limit(limit)?;
            let rows: Vec<Row> = with_pool!(self, read, pool => {
                let list = sqlx::query_as(LIST).bind(after).bind(limit);
                list.fetch_all(pool).await.map_err(StoreError::from)?
            });
            let mut accounts = Vec::with_capacity(rows.len());
            for row in rows {
                accounts.push(self.with_projects(row).await?);
            }
            Ok(accounts)
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Account> {
        Box::pin(async move {
            let row: Option<Row> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
                get.map_err(StoreError::from)?
            });
            Ok(self.with_projects(row.ok_or(Refusal::NotFound)?).await?)
        })
    }

    fn create<'a>(
        &'a self,
        command: Command,
        new: NewAccount<'a>,
        answer: Render<'a, Account>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let account = make(work.change(), new).await?;
            work.finish(answer(account)?).await
        })
    }

    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        edit: AccountEdit<'a>,
    ) -> Answer<'a, Account> {
        const SET: &str =
            "UPDATE accounts SET name = $1, revision = $2, updated_at = $3 WHERE id = $4";
        Box::pin(async move {
            let mut change = self.change().await?;
            let mut account = lock_at(&mut change, id, expected).await?;
            if let Some(projects) = edit.projects {
                account.projects = limit_to(&mut change, id, projects).await?;
            }
            if let Some(name) = edit.name {
                name.clone_into(&mut account.name);
            }
            account.revision += 1;
            account.updated_at = Utc::now();
            in_change!(&mut change, connection => {
                let set = sqlx::query(SET).bind(&account.name).bind(account.revision);
                let set = set.bind(account.updated_at).bind(id).execute(connection).await;
                set.map_err(StoreError::from)?;
            });
            change.commit().await?;
            Ok(account)
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        const DELETE: &str = "DELETE FROM accounts WHERE id = $1";
        Box::pin(async move {
            let mut change = self.change().await?;
            lock_at(&mut change, id, expected).await?;
            in_change!(&mut change, connection => {
                let delete = sqlx::query(DELETE).bind(id).execute(connection).await;
                delete.map_err(StoreError::from)?;
            });
            Ok(change.commit().await?)
        })
    }
}
