//! Accounts, and the projects that each is for.

use super::{RUNNING, drivers};
use crate::{
    domain::{
        Account, AccountEdit, Accounts, Answer, Command, Named, NewAccount, Refusal, Render,
        same_revision,
    },
    store::{
        Begun, Change, Database, StoreError, as_limit,
        commands::{in_change, unused},
        database::with_pool,
        failed, projects, random,
    },
};
use chrono::{DateTime, Utc};
use std::collections::BTreeSet;

pub(super) const IN_USE: &str = "a profile has this account: give it another one first";

pub(super) const NEEDED: &str = "a project names a profile with this account, which would not be \
    for that project any more: change the project first";

pub(in crate::store) const BUSY: &str =
    "an operation runs for this account: wait for its end, or cancel it";

/// An account with one of its projects, or with none, and the last operation
/// for it when that ended well.
type Row = (
    String,
    String,
    String,
    String,
    i64,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<String>,
    Option<String>,
);

/// The accounts of `rows`, where those of one account follow each other.
fn accounts(rows: Vec<Row>) -> Vec<Account> {
    let mut accounts: Vec<Account> = Vec::new();
    for (id, driver, name, method, revision, created_at, updated_at, project, last) in rows {
        match accounts.last_mut() {
            Some(last) if last.id == id => last.projects.extend(project),
            _ => accounts.push(Account {
                id,
                driver,
                name,
                method,
                projects: project.into_iter().collect(),
                signed_in: last.map(|kind| kind == "account_sign_in"),
                revision,
                created_at,
                updated_at,
            }),
        }
    }
    accounts
}

/// Read the accounts that a query finds, with their projects: in one statement,
/// as between two of them an account could lose its projects, and one without
/// any is for all.
macro_rules! accounts {
    ($found:literal) => {
        concat!(
            "SELECT a.id, a.driver_id, a.name, a.method, a.revision, a.created_at, \
             a.updated_at, p.project_id, (SELECT CASE WHEN o.state = 'succeeded' THEN o.kind END \
             FROM operations o WHERE o.subject = a.id AND o.state <> 'running' \
             ORDER BY o.ended_at DESC, o.id DESC LIMIT 1) FROM (SELECT * FROM accounts ",
            $found,
            ") a LEFT JOIN account_projects p ON p.account_id = a.id ORDER BY a.id, p.project_id"
        )
    };
}

const GET: &str = accounts!("WHERE id = $1");

/// Lock the row of an account until the change ends. Returns its driver.
pub(in crate::store) async fn lock(
    change: &mut Change,
    id: &str,
) -> Result<Option<String>, StoreError> {
    const LOCK: &str = "UPDATE accounts SET revision = revision WHERE id = $1 RETURNING driver_id";
    Ok(in_change!(change, connection => {
        sqlx::query_scalar(LOCK).bind(id).fetch_optional(connection).await?
    }))
}

/// Lock an account that is at the revision `expected`, and read it.
async fn lock_at(change: &mut Change, id: &str, expected: i64) -> Result<Account, Refusal> {
    lock(change, id).await?;
    let rows: Vec<Row> = in_change!(change, connection => {
        let get = sqlx::query_as(GET).bind(id).fetch_all(connection).await;
        get.map_err(StoreError::from)?
    });
    let found = accounts(rows).pop().ok_or(Refusal::NotFound)?;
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
        signed_in: None,
        revision: 1,
        created_at: now,
        updated_at: now,
    };
    add(change, &account).await?;
    account.projects = limit_to(change, &account.id, new.projects).await?;
    Ok(account)
}

impl Accounts for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Account>> {
        const LIST: &str = accounts!("WHERE id > $1 ORDER BY id LIMIT $2");
        Box::pin(async move {
            let after = after.unwrap_or_default();
            let limit = as_limit(limit)?;
            let rows: Vec<Row> = with_pool!(self, read, pool => {
                let list = sqlx::query_as(LIST).bind(after).bind(limit);
                list.fetch_all(pool).await.map_err(StoreError::from)?
            });
            Ok(accounts(rows))
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Account> {
        Box::pin(async move {
            let rows: Vec<Row> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(GET).bind(id).fetch_all(pool).await;
                get.map_err(StoreError::from)?
            });
            accounts(rows).pop().ok_or(Refusal::NotFound)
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
            if let Some(only) = edit.projects {
                account.projects = limit_to(&mut change, id, only).await?;
                if projects::is_account_elsewhere(&mut change, id).await? {
                    return Err(Refusal::Conflict(NEEDED));
                }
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
        const PROFILES: &str = "SELECT count(*) FROM profiles WHERE account_id = $1";
        const DELETE: &str = "DELETE FROM accounts WHERE id = $1";
        Box::pin(async move {
            let mut change = self.change().await?;
            lock_at(&mut change, id, expected).await?;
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
