//! Resources and their versions.

use crate::{
    domain::{
        Answer, Command, NewResource, Refusal, Render, Resource, ResourceEdit, ResourceVersion,
        Resources, check_source, same_revision,
    },
    store::{
        Begun, Change, Database, StoreError, as_limit,
        commands::{in_change, unused},
        database::with_pool,
        failed, random,
    },
};
use chrono::{DateTime, Utc};
use ring::digest::{SHA256, digest};
use sqlx::FromRow;

pub(super) const IN_USE: &str = "a role has this resource: take it out of the role first";
pub(super) const CHOSEN: &str = "a profile chooses this resource: change the profile first";

#[derive(FromRow)]
struct VersionRow {
    version: i64,
    content: String,
    source: Option<String>,
    note: Option<String>,
    digest: String,
    saved_at: DateTime<Utc>,
}

impl From<VersionRow> for ResourceVersion {
    fn from(row: VersionRow) -> Self {
        Self {
            version: row.version,
            content: row.content,
            source: row.source,
            note: row.note,
            digest: row.digest,
            created_at: row.saved_at,
        }
    }
}

#[derive(FromRow)]
struct ResourceRow {
    id: String,
    kind: String,
    name: String,
    description: String,
    revision: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    #[sqlx(flatten)]
    current: VersionRow,
}

impl From<ResourceRow> for Resource {
    fn from(row: ResourceRow) -> Self {
        Self {
            id: row.id,
            kind: row.kind,
            name: row.name,
            description: row.description,
            revision: row.revision,
            current: row.current.into(),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// What a `ResourceRow` is read from, up to the condition.
macro_rules! resources {
    ($rest:literal) => {
        concat!(
            "SELECT r.id, r.kind, r.name, r.description, r.revision, r.created_at, r.updated_at, \
             v.version, v.content, v.source, v.note, v.digest, v.created_at AS saved_at \
             FROM resources r JOIN resource_versions v \
             ON v.resource_id = r.id AND v.version = r.version ",
            $rest
        )
    };
}

/// The next version of a resource.
fn version(
    number: i64,
    content: &str,
    source: Option<&str>,
    note: Option<&str>,
) -> ResourceVersion {
    let hash = digest(&SHA256, content.as_bytes());
    ResourceVersion {
        version: number,
        content: content.to_owned(),
        source: source.map(ToOwned::to_owned),
        note: note.map(ToOwned::to_owned),
        digest: format!("sha256:{}", random::hex(hash.as_ref())),
        created_at: Utc::now(),
    }
}

/// Lock the row of a resource until the change ends; false when there is none.
pub(super) async fn lock(change: &mut Change, id: &str) -> Result<bool, StoreError> {
    const LOCK: &str = "UPDATE resources SET revision = revision WHERE id = $1";
    let found = in_change!(change, connection => {
        sqlx::query(LOCK).bind(id).execute(connection).await?.rows_affected()
    });
    Ok(found > 0)
}

/// Lock a resource that is at the revision `expected`, and read it.
async fn lock_at(change: &mut Change, id: &str, expected: i64) -> Result<Resource, Refusal> {
    const GET: &str = resources!("WHERE r.id = $1");
    if !lock(change, id).await? {
        return Err(Refusal::NotFound);
    }
    let row: ResourceRow = in_change!(change, connection => {
        let get = sqlx::query_as(GET).bind(id).fetch_one(connection).await;
        get.map_err(StoreError::from)?
    });
    same_revision(expected, row.revision)?;
    Ok(row.into())
}

async fn add_version(
    change: &mut Change,
    id: &str,
    version: &ResourceVersion,
) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO resource_versions \
        (resource_id, version, content, source, note, digest, created_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7)";
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(id).bind(version.version).bind(&version.content);
        let add = add.bind(&version.source).bind(&version.note).bind(&version.digest);
        add.bind(version.created_at).execute(connection).await?;
    });
    Ok(())
}

async fn add(change: &mut Change, resource: &Resource) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO resources \
        (id, kind, name, description, version, revision, created_at, updated_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&resource.id).bind(&resource.kind);
        let add = add.bind(&resource.name).bind(&resource.description);
        let add = add.bind(resource.current.version).bind(resource.revision);
        let add = add.bind(resource.created_at).bind(resource.updated_at);
        add.execute(connection).await?;
    });
    add_version(change, &resource.id, &resource.current).await
}

async fn write(change: &mut Change, resource: &Resource) -> Result<(), StoreError> {
    const SET: &str = "UPDATE resources SET name = $1, description = $2, version = $3, \
        revision = $4, updated_at = $5 WHERE id = $6";
    in_change!(change, connection => {
        let set = sqlx::query(SET).bind(&resource.name).bind(&resource.description);
        let set = set.bind(resource.current.version).bind(resource.revision);
        let set = set.bind(resource.updated_at).bind(&resource.id);
        set.execute(connection).await?;
    });
    Ok(())
}

async fn edit(
    change: &mut Change,
    resource: &mut Resource,
    edit: ResourceEdit<'_>,
) -> Result<(), Refusal> {
    let old = &resource.current;
    let source = edit.source.unwrap_or(old.source.as_deref());
    check_source(&resource.kind, source)?;
    if edit.content != old.content || source != old.source.as_deref() {
        let next = version(old.version + 1, edit.content, source, edit.note);
        add_version(change, &resource.id, &next).await?;
        resource.current = next;
    }
    if let Some(name) = edit.name {
        name.clone_into(&mut resource.name);
    }
    if let Some(description) = edit.description {
        description.clone_into(&mut resource.description);
    }
    resource.revision += 1;
    resource.updated_at = Utc::now();
    Ok(write(change, resource).await?)
}

impl Resources for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Resource>> {
        const LIST: &str = resources!("WHERE r.id > $1 ORDER BY r.id LIMIT $2");
        Box::pin(async move {
            let after = after.unwrap_or_default();
            let limit = as_limit(limit)?;
            let rows: Vec<ResourceRow> = with_pool!(self, read, pool => {
                let list = sqlx::query_as(LIST).bind(after).bind(limit);
                list.fetch_all(pool).await.map_err(StoreError::from)?
            });
            Ok(rows.into_iter().map(Resource::from).collect())
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Resource> {
        const GET: &str = resources!("WHERE r.id = $1");
        Box::pin(async move {
            let row: Option<ResourceRow> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
                get.map_err(StoreError::from)?
            });
            row.map(Resource::from).ok_or(Refusal::NotFound)
        })
    }

    fn create<'a>(
        &'a self,
        command: Command,
        new: NewResource<'a>,
        answer: Render<'a, Resource>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            check_source(new.kind, new.source)?;
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let current = version(1, new.content, new.source, None);
            let resource = Resource {
                id: random::id(current.created_at).map_err(failed)?,
                kind: new.kind.to_owned(),
                name: new.name.to_owned(),
                description: new.description.to_owned(),
                revision: 1,
                created_at: current.created_at,
                updated_at: current.created_at,
                current,
            };
            add(work.change(), &resource).await?;
            work.finish(answer(resource)?).await
        })
    }

    fn update<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        with: ResourceEdit<'a>,
    ) -> Answer<'a, Resource> {
        Box::pin(async move {
            let mut change = self.change().await?;
            let mut resource = lock_at(&mut change, id, expected).await?;
            edit(&mut change, &mut resource, with).await?;
            change.commit().await?;
            Ok(resource)
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        const ROLES: &str = "SELECT count(*) FROM role_resources WHERE resource_id = $1";
        const PROFILES: &str = "SELECT count(*) FROM profile_resources WHERE resource_id = $1";
        const DELETE: &str = "DELETE FROM resources WHERE id = $1";
        Box::pin(async move {
            let mut change = self.change().await?;
            lock_at(&mut change, id, expected).await?;
            unused(&mut change, id, ROLES, IN_USE).await?;
            unused(&mut change, id, PROFILES, CHOSEN).await?;
            in_change!(&mut change, connection => {
                let delete = sqlx::query(DELETE).bind(id).execute(connection).await;
                delete.map_err(StoreError::from)?;
            });
            Ok(change.commit().await?)
        })
    }

    fn versions<'a>(
        &'a self,
        id: &'a str,
        before: Option<i64>,
        limit: usize,
    ) -> Answer<'a, Vec<ResourceVersion>> {
        const LIST: &str = "SELECT version, content, source, note, digest, \
            created_at AS saved_at FROM resource_versions \
            WHERE resource_id = $1 AND version < $2 ORDER BY version DESC LIMIT $3";
        Box::pin(async move {
            Resources::get(self, id).await?;
            let limit = as_limit(limit)?;
            let rows: Vec<VersionRow> = with_pool!(self, read, pool => {
                let list = sqlx::query_as(LIST).bind(id).bind(before.unwrap_or(i64::MAX));
                list.bind(limit).fetch_all(pool).await.map_err(StoreError::from)?
            });
            Ok(rows.into_iter().map(ResourceVersion::from).collect())
        })
    }
}
