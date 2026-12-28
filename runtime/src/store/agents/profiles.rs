//! Profiles, and the records that each names.

use super::{accounts, drivers, resources, roles};
use crate::{
    domain::{
        Answer, Command, Named, Profile, ProfileText, Profiles, Refusal, Render, same_revision,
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

const ELSEWHERE: &str = "a project names this profile, and this account is not for that project";
pub(super) const HAS_PROJECTS: &str = "a project names this profile: give it another one first";
pub(super) const HAS_WORKFLOWS: &str =
    "a published version of a workflow names this profile, and never changes";

type Row = (String, i64, String, DateTime<Utc>, DateTime<Utc>);

fn profile((id, revision, text, created_at, updated_at): Row) -> Profile {
    Profile {
        id,
        revision,
        text,
        created_at,
        updated_at,
    }
}

const GET: &str =
    "SELECT id, revision, profile, created_at, updated_at FROM profiles WHERE id = $1";

/// Lock the row of a profile until the change ends. Returns its account.
pub(in crate::store) async fn lock(
    change: &mut Change,
    id: &str,
) -> Result<Option<Option<String>>, StoreError> {
    const LOCK: &str = "UPDATE profiles SET revision = revision WHERE id = $1 RETURNING account_id";
    Ok(in_change!(change, connection => {
        sqlx::query_scalar(LOCK).bind(id).fetch_optional(connection).await?
    }))
}

/// Lock a profile that is at the revision `expected`, and read it.
async fn lock_at(change: &mut Change, id: &str, expected: i64) -> Result<Profile, Refusal> {
    lock(change, id).await?;
    let row: Option<Row> = in_change!(change, connection => {
        let get = sqlx::query_as(GET).bind(id).fetch_optional(connection).await;
        get.map_err(StoreError::from)?
    });
    let found = row.map(profile).ok_or(Refusal::NotFound)?;
    same_revision(expected, found.revision)?;
    Ok(found)
}

/// Lock the records that a profile names, and refuse one that is not there.
///
/// Everyone locks them in this order, so that no two changes wait for each
/// other: an account is locked after its driver, and before its projects.
async fn check(change: &mut Change, text: ProfileText<'_>) -> Result<(), Refusal> {
    if !roles::lock(change, text.role).await? {
        return Err(Refusal::Unfit(Named::Role, "there is no such role"));
    }
    if !drivers::lock(change, text.driver).await? {
        let why = "there is no such agent driver";
        return Err(Refusal::Unfit(Named::Driver, why));
    }
    if let Some(account) = text.account {
        let driver = accounts::lock(change, account).await?;
        let driver = driver.ok_or(Refusal::Unfit(Named::Account, "there is no such account"))?;
        if driver != text.driver {
            let why = "this account signs in to another agent driver";
            return Err(Refusal::Unfit(Named::Account, why));
        }
    }
    check_choices(change, text).await
}

async fn check_choices(change: &mut Change, text: ProfileText<'_>) -> Result<(), Refusal> {
    let all = text.resources;
    for resource in all.iter().map(|one| &one.resource).collect::<BTreeSet<_>>() {
        if !resources::lock(change, resource).await? {
            let at = all.iter().position(|one| one.resource == *resource);
            let named = Named::Chosen(at.unwrap_or_default());
            return Err(Refusal::Unfit(named, "there is no such resource"));
        }
    }
    let projects = all.iter().filter_map(|one| one.project.as_ref());
    for project in projects.collect::<BTreeSet<_>>() {
        if projects::lock(change, project).await?.is_none() {
            let at = all
                .iter()
                .position(|one| one.project.as_ref() == Some(project));
            let named = Named::ChosenFor(at.unwrap_or_default());
            return Err(Refusal::Unfit(named, "there is no such project"));
        }
    }
    Ok(())
}

/// Make the resources and projects of `text` the ones that a profile names.
async fn link(change: &mut Change, id: &str, text: ProfileText<'_>) -> Result<(), StoreError> {
    const CLEAR: [&str; 2] = [
        "DELETE FROM profile_resources WHERE profile_id = $1",
        "DELETE FROM profile_projects WHERE profile_id = $1",
    ];
    const RESOURCE: &str = "INSERT INTO profile_resources (profile_id, resource_id) \
        VALUES ($1, $2) ON CONFLICT DO NOTHING";
    const PROJECT: &str = "INSERT INTO profile_projects (profile_id, project_id) \
        VALUES ($1, $2) ON CONFLICT DO NOTHING";
    in_change!(change, connection => {
        for clear in CLEAR {
            sqlx::query(clear).bind(id).execute(&mut *connection).await?;
        }
        for one in text.resources {
            let add = sqlx::query(RESOURCE).bind(id).bind(&one.resource);
            add.execute(&mut *connection).await?;
            if let Some(project) = &one.project {
                let add = sqlx::query(PROJECT).bind(id).bind(project);
                add.execute(&mut *connection).await?;
            }
        }
    });
    Ok(())
}

async fn make(change: &mut Change, text: ProfileText<'_>) -> Result<Profile, Refusal> {
    const ADD: &str = "INSERT INTO profiles \
        (id, role_id, driver_id, account_id, revision, profile, created_at, updated_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";
    check(change, text).await?;
    let now = Utc::now();
    let profile = Profile {
        id: random::id(now).map_err(failed)?,
        revision: 1,
        text: text.json.to_owned(),
        created_at: now,
        updated_at: now,
    };
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&profile.id).bind(text.role).bind(text.driver);
        let add = add.bind(text.account).bind(profile.revision).bind(&profile.text);
        let add = add.bind(now).bind(now).execute(connection).await;
        add.map_err(StoreError::from)?;
    });
    link(change, &profile.id, text).await?;
    Ok(profile)
}

impl Profiles for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Profile>> {
        const LIST: &str = "SELECT id, revision, profile, created_at, updated_at \
            FROM profiles WHERE id > $1 ORDER BY id LIMIT $2";
        Box::pin(async move {
            let after = after.unwrap_or_default();
            let limit = as_limit(limit)?;
            let rows: Vec<Row> = with_pool!(self, read, pool => {
                let list = sqlx::query_as(LIST).bind(after).bind(limit);
                list.fetch_all(pool).await.map_err(StoreError::from)?
            });
            Ok(rows.into_iter().map(profile).collect())
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Profile> {
        Box::pin(async move {
            let row: Option<Row> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
                get.map_err(StoreError::from)?
            });
            row.map(profile).ok_or(Refusal::NotFound)
        })
    }

    fn create<'a>(
        &'a self,
        command: Command,
        text: ProfileText<'a>,
        answer: Render<'a, Profile>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let profile = make(work.change(), text).await?;
            work.finish(answer(profile)?).await
        })
    }

    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        text: ProfileText<'a>,
    ) -> Answer<'a, Profile> {
        const SET: &str = "UPDATE profiles SET role_id = $1, driver_id = $2, account_id = $3, \
            profile = $4, revision = $5, updated_at = $6 WHERE id = $7";
        Box::pin(async move {
            let mut change = self.change().await?;
            let mut profile = lock_at(&mut change, id, expected).await?;
            check(&mut change, text).await?;
            text.json.clone_into(&mut profile.text);
            profile.revision += 1;
            profile.updated_at = Utc::now();
            in_change!(&mut change, connection => {
                let set = sqlx::query(SET).bind(text.role).bind(text.driver).bind(text.account);
                let set = set.bind(text.json).bind(profile.revision).bind(profile.updated_at);
                set.bind(id).execute(connection).await.map_err(StoreError::from)?;
            });
            link(&mut change, id, text).await?;
            if projects::is_profile_elsewhere(&mut change, id).await? {
                return Err(Refusal::Unfit(Named::Account, ELSEWHERE));
            }
            change.commit().await?;
            Ok(profile)
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        const PROJECTS: &str = "SELECT count(*) FROM project_profiles WHERE profile_id = $1";
        const WORKFLOWS: &str = "SELECT count(*) FROM workflow_profiles WHERE profile_id = $1";
        const DELETE: &str = "DELETE FROM profiles WHERE id = $1";
        Box::pin(async move {
            let mut change = self.change().await?;
            lock_at(&mut change, id, expected).await?;
            unused(&mut change, id, PROJECTS, HAS_PROJECTS).await?;
            unused(&mut change, id, WORKFLOWS, HAS_WORKFLOWS).await?;
            in_change!(&mut change, connection => {
                let delete = sqlx::query(DELETE).bind(id).execute(connection).await;
                delete.map_err(StoreError::from)?;
            });
            Ok(change.commit().await?)
        })
    }
}
