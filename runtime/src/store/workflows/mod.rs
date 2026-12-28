//! Workflows, their versions and the rows of the projects.
//!
//! A change first locks the row of each workflow that it is about, and then
//! looks: PostgreSQL runs changes next to each other, and what one saw has to
//! hold until it ends.

mod mappings;
#[cfg(test)]
pub(super) mod tests;

use super::{
    Begun, Change, Database, StoreError, agents, as_limit, commands::in_change,
    database::with_pool, failed, projects, random,
};
use crate::domain::{
    Answer, BuiltIn, Check, Command, Edit, Mappings, Named, NewWorkflow, Published, Refusal,
    Render, Row, Version, Workflow, Workflows, same_revision,
};
use amaru_workflow::model::Item;
use chrono::{DateTime, Utc};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use sqlx::FromRow;
use std::collections::BTreeSet;

const BUILT_IN: &str = "this workflow comes with Amaru Runtime: change a copy of it";
const ASSIGNED: &str = "a project gives this workflow its items: give them another one first";
const OTHER_ITEMS: &str = "a project gives this workflow items that this version cannot run on: \
    give them another one first";
const SAVED: &str = "someone saved this draft just now: look at it, and publish it again";
const PUBLISHED: &str = "this version is published, and never changes: save a new draft";

/// The text that a value without fields has in JSON.
fn name_of(value: impl Serialize) -> Result<String, Refusal> {
    match serde_json::to_value(value).map_err(|e| failed(e.into()))? {
        Value::String(name) => Ok(name),
        other => Err(Refusal::Failed(format!("{other} is no name").into())),
    }
}

fn from_name<T: DeserializeOwned>(name: String) -> Result<T, Refusal> {
    serde_json::from_value(Value::String(name)).map_err(|e| failed(e.into()))
}

#[derive(FromRow)]
struct WorkflowRow {
    id: String,
    project_id: Option<String>,
    name: String,
    description: String,
    builtin: bool,
    archived: bool,
    revision: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    published: Option<i64>,
    runs_on: Option<String>,
    draft: Option<i64>,
}

/// What a `WorkflowRow` is read from, up to the condition.
macro_rules! workflows {
    ($rest:literal) => {
        concat!(
            "SELECT id, project_id, name, description, builtin, archived, revision, created_at, \
             updated_at, p.version AS published, p.runs_on AS runs_on, d.version AS draft \
             FROM workflows \
             LEFT JOIN workflow_versions p ON p.workflow_id = id AND p.version = \
             (SELECT max(version) FROM workflow_versions \
             WHERE workflow_id = workflows.id AND published_at IS NOT NULL) \
             LEFT JOIN workflow_versions d ON d.workflow_id = id AND d.published_at IS NULL ",
            $rest
        )
    };
}

impl TryFrom<WorkflowRow> for Workflow {
    type Error = Refusal;

    fn try_from(row: WorkflowRow) -> Result<Self, Refusal> {
        Ok(Self {
            id: row.id,
            project: row.project_id,
            name: row.name,
            description: row.description,
            builtin: row.builtin,
            archived: row.archived,
            revision: row.revision,
            published: row.published,
            runs_on: row.runs_on.map(from_name).transpose()?,
            draft: row.draft,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(FromRow)]
struct VersionRow {
    workflow_id: String,
    version: i64,
    graph: String,
    note: String,
    digest: Option<String>,
    published_at: Option<DateTime<Utc>>,
}

impl From<VersionRow> for Version {
    fn from(row: VersionRow) -> Self {
        let published = row.published_at.zip(row.digest);
        Self {
            workflow: row.workflow_id,
            version: row.version,
            graph: row.graph,
            note: row.note,
            published: published.map(|(at, digest)| Published { at, digest }),
        }
    }
}

/// Lock the row of a workflow until the change ends, and read it.
async fn lock(change: &mut Change, id: &str) -> Result<Option<Workflow>, Refusal> {
    // Both databases have it, unlike `FOR UPDATE`.
    const LOCK: &str = "UPDATE workflows SET revision = revision WHERE id = $1";
    const GET: &str = workflows!("WHERE id = $1");
    let row: Option<WorkflowRow> = in_change!(change, connection => {
        let locked = sqlx::query(LOCK).bind(id).execute(&mut *connection).await;
        locked.map_err(StoreError::from)?;
        let get = sqlx::query_as(GET).bind(id).fetch_optional(connection).await;
        get.map_err(StoreError::from)?
    });
    row.map(Workflow::try_from).transpose()
}

/// Lock a workflow that its operator may change.
async fn lock_own(change: &mut Change, id: &str) -> Result<Workflow, Refusal> {
    let workflow = lock(change, id).await?.ok_or(Refusal::NotFound)?;
    if workflow.builtin {
        return Err(Refusal::Conflict(BUILT_IN));
    }
    Ok(workflow)
}

/// The kinds of items that projects give a workflow, each once.
async fn given(change: &mut Change, id: &str) -> Result<Vec<Item>, Refusal> {
    const GIVEN: &str = "SELECT DISTINCT item FROM workflow_mappings WHERE workflow_id = $1";
    let items: Vec<String> = in_change!(change, connection => {
        let given = sqlx::query_scalar(GIVEN).bind(id).fetch_all(connection).await;
        given.map_err(StoreError::from)?
    });
    items.into_iter().map(from_name).collect()
}

async fn version_in(
    change: &mut Change,
    id: &str,
    version: i64,
) -> Result<Option<Version>, StoreError> {
    let row: Option<VersionRow> = in_change!(change, connection => {
        let get = sqlx::query_as(VERSION).bind(id).bind(version);
        get.fetch_optional(connection).await?
    });
    Ok(row.map(Version::from))
}

const VERSION: &str = "SELECT workflow_id, version, graph, note, digest, published_at \
    FROM workflow_versions WHERE workflow_id = $1 AND version = $2";

/// Write what `workflow` has, with the next revision.
async fn write(change: &mut Change, workflow: &mut Workflow) -> Result<(), StoreError> {
    const SET: &str = "UPDATE workflows SET name = $1, description = $2, archived = $3, \
        revision = $4, updated_at = $5 WHERE id = $6";
    workflow.revision += 1;
    workflow.updated_at = Utc::now();
    in_change!(change, connection => {
        let set = sqlx::query(SET).bind(&workflow.name).bind(&workflow.description);
        let set = set.bind(workflow.archived).bind(workflow.revision);
        let set = set.bind(workflow.updated_at).bind(&workflow.id);
        set.execute(connection).await?;
    });
    Ok(())
}

async fn add(change: &mut Change, workflow: &Workflow) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO workflows (id, project_id, name, description, builtin, \
        archived, revision, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&workflow.id).bind(&workflow.project);
        let add = add.bind(&workflow.name).bind(&workflow.description);
        let add = add.bind(workflow.builtin).bind(workflow.archived).bind(workflow.revision);
        let add = add.bind(workflow.created_at).bind(workflow.updated_at);
        add.execute(connection).await?;
    });
    Ok(())
}

/// Add a version. One that is `published` runs on the second part.
async fn add_version(
    change: &mut Change,
    version: &Version,
    runs_on: Option<String>,
) -> Result<(), StoreError> {
    const ADD: &str = "INSERT INTO workflow_versions \
        (workflow_id, version, graph, note, runs_on, digest, published_at) \
        VALUES ($1, $2, $3, $4, $5, $6, $7)";
    let published = version.published.as_ref();
    in_change!(change, connection => {
        let add = sqlx::query(ADD).bind(&version.workflow).bind(version.version);
        let add = add.bind(&version.graph).bind(&version.note).bind(runs_on);
        let add = add.bind(published.map(|p| &p.digest)).bind(published.map(|p| p.at));
        add.execute(connection).await?;
    });
    Ok(())
}

/// The graph that a copy of `workflow` starts with: the one being edited, or the
/// newest.
async fn graph_of(change: &mut Change, workflow: &Workflow) -> Result<String, Refusal> {
    let newest = workflow.draft.or(workflow.published).unwrap_or_default();
    let version = version_in(change, &workflow.id, newest).await?;
    let version = version.ok_or_else(|| Refusal::Failed("a workflow without a version".into()))?;
    Ok(version.graph)
}

async fn make(change: &mut Change, new: NewWorkflow<'_>) -> Result<Workflow, Refusal> {
    if let Some(project) = new.project
        && projects::lock(change, project).await?.is_none()
    {
        return Err(Refusal::Unfit(Named::Project, "there is no such project"));
    }
    let source = lock(change, new.copy_of).await?;
    let source = source.ok_or(Refusal::Unfit(Named::Copied, "there is no such workflow"))?;
    let graph = graph_of(change, &source).await?;
    let mut workflow = unpublished(new.name, new.description);
    workflow.id = random::id(workflow.created_at).map_err(failed)?;
    workflow.project = new.project.map(ToOwned::to_owned);
    workflow.draft = Some(1);
    workflow.revision = 1;
    add(change, &workflow).await?;
    let draft = Version {
        workflow: workflow.id.clone(),
        version: 1,
        graph,
        note: String::new(),
        published: None,
    };
    add_version(change, &draft, None).await?;
    Ok(workflow)
}

/// Lock the profiles that a graph names. Returns those that are there.
async fn lock_named(
    change: &mut Change,
    graph: &str,
    check: Check<'_>,
) -> Result<BTreeSet<String>, Refusal> {
    let mut there = (check.profiles)(graph)?;
    for id in there.clone() {
        if agents::lock_profile(change, &id).await?.is_none() {
            there.remove(&id);
        }
    }
    Ok(there)
}

/// Write that `draft` is published, and the profiles that it names.
async fn set_published(
    change: &mut Change,
    draft: &Version,
    runs_on: Option<String>,
    profiles: &BTreeSet<String>,
) -> Result<(), StoreError> {
    const SET: &str = "UPDATE workflow_versions SET runs_on = $1, digest = $2, \
        published_at = $3 WHERE workflow_id = $4 AND version = $5 AND published_at IS NULL";
    const PROFILE: &str = "INSERT INTO workflow_profiles (workflow_id, version, profile_id) \
        VALUES ($1, $2, $3)";
    let published = draft.published.as_ref();
    let (id, version) = (&draft.workflow, draft.version);
    in_change!(change, connection => {
        let set = sqlx::query(SET).bind(runs_on).bind(published.map(|p| &p.digest));
        let set = set.bind(published.map(|p| p.at)).bind(id).bind(version);
        set.execute(&mut *connection).await?;
        for profile in profiles {
            let add = sqlx::query(PROFILE).bind(id).bind(version).bind(profile);
            add.execute(&mut *connection).await?;
        }
    });
    Ok(())
}

/// Freeze the draft with the number `version`.
async fn freeze(
    change: &mut Change,
    (id, version): (&str, i64),
    check: Check<'_>,
) -> Result<Version, Refusal> {
    // A project is locked after the profiles that it names and before a
    // workflow, so the profiles come first here too.
    let seen = version_in(change, id, version).await?;
    let seen = seen.ok_or(Refusal::NotFound)?.graph;
    let there = lock_named(change, &seen, check).await?;
    let mut workflow = lock_own(change, id).await?;
    let draft = version_in(change, id, version).await?;
    let mut draft = draft.ok_or(Refusal::NotFound)?;
    if draft.published.is_some() {
        return Err(Refusal::Conflict(PUBLISHED));
    }
    if draft.graph != seen {
        return Err(Refusal::Conflict(SAVED));
    }
    let checked = (check.graph)(&draft.graph, &there)?;
    let given = given(change, id).await?;
    if given.iter().any(|item| Some(*item) != checked.runs_on) {
        return Err(Refusal::Conflict(OTHER_ITEMS));
    }
    draft.published = Some(Published {
        at: Utc::now(),
        digest: checked.digest,
    });
    let runs_on = checked.runs_on.map(name_of).transpose()?;
    set_published(change, &draft, runs_on, &there).await?;
    write(change, &mut workflow).await?;
    Ok(draft)
}

async fn set_draft(
    change: &mut Change,
    (id, expected): (&str, i64),
    graph: &str,
    note: &str,
) -> Result<Version, Refusal> {
    const SET: &str = "UPDATE workflow_versions SET graph = $1, note = $2 \
        WHERE workflow_id = $3 AND version = $4 AND published_at IS NULL";
    let mut workflow = lock_own(change, id).await?;
    same_revision(expected, workflow.revision)?;
    let next = workflow.published.unwrap_or_default() + 1;
    let draft = Version {
        workflow: id.to_owned(),
        version: workflow.draft.unwrap_or(next),
        graph: graph.to_owned(),
        note: note.to_owned(),
        published: None,
    };
    if workflow.draft.is_some() {
        in_change!(change, connection => {
            let set = sqlx::query(SET).bind(graph).bind(note).bind(id).bind(draft.version);
            set.execute(connection).await.map_err(StoreError::from)?;
        });
    } else {
        add_version(change, &draft, None).await?;
    }
    write(change, &mut workflow).await?;
    Ok(draft)
}

impl Database {
    /// Add the workflows that come with this build, and publish a new version of
    /// each whose graph is another one than before.
    pub async fn bring_built_in(&self, all: &[BuiltIn]) -> Result<(), Refusal> {
        for one in all {
            let mut change = self.change().await?;
            bring(&mut change, one).await?;
            change.commit().await?;
        }
        Ok(())
    }

    async fn workflow_list(&self, after: &str, limit: i64) -> Result<Vec<WorkflowRow>, StoreError> {
        const LIST: &str = workflows!("WHERE id > $1 ORDER BY id LIMIT $2");
        Ok(with_pool!(self, read, pool => {
            sqlx::query_as(LIST).bind(after).bind(limit).fetch_all(pool).await?
        }))
    }

    async fn workflow(&self, id: &str) -> Result<Workflow, Refusal> {
        const GET: &str = workflows!("WHERE id = $1");
        let row: Option<WorkflowRow> = with_pool!(self, read, pool => {
            let get = sqlx::query_as(GET).bind(id).fetch_optional(pool).await;
            get.map_err(StoreError::from)?
        });
        row.ok_or(Refusal::NotFound)?.try_into()
    }

    async fn version_list(
        &self,
        id: &str,
        before: i64,
        limit: i64,
    ) -> Result<Vec<VersionRow>, StoreError> {
        const LIST: &str = "SELECT workflow_id, version, graph, note, digest, published_at \
            FROM workflow_versions WHERE workflow_id = $1 AND version < $2 \
            ORDER BY version DESC LIMIT $3";
        Ok(with_pool!(self, read, pool => {
            let list = sqlx::query_as(LIST).bind(id).bind(before).bind(limit);
            list.fetch_all(pool).await?
        }))
    }
}

/// A workflow of now, before it has an id and a version.
fn unpublished(name: &str, description: &str) -> Workflow {
    let now = Utc::now();
    Workflow {
        id: String::new(),
        project: None,
        name: name.to_owned(),
        description: description.to_owned(),
        builtin: false,
        archived: false,
        revision: 0,
        published: None,
        runs_on: None,
        draft: None,
        created_at: now,
        updated_at: now,
    }
}

async fn add_published(change: &mut Change, one: &BuiltIn, version: i64) -> Result<(), Refusal> {
    let version = Version {
        workflow: one.id.clone(),
        version,
        graph: one.graph.clone(),
        note: String::new(),
        published: Some(Published {
            at: Utc::now(),
            digest: one.checked.digest.clone(),
        }),
    };
    let runs_on = one.checked.runs_on.map(name_of).transpose()?;
    Ok(add_version(change, &version, runs_on).await?)
}

async fn bring(change: &mut Change, one: &BuiltIn) -> Result<(), Refusal> {
    let (mut workflow, graph) = match lock(change, &one.id).await? {
        Some(workflow) => {
            let graph = graph_of(change, &workflow).await?;
            (workflow, Some(graph))
        }
        None => {
            let mut workflow = unpublished(one.name, one.description);
            one.id.clone_into(&mut workflow.id);
            workflow.builtin = true;
            add(change, &workflow).await?;
            (workflow, None)
        }
    };
    let same_graph = graph.is_some_and(|graph| graph == one.graph);
    if same_graph && workflow.name == one.name && workflow.description == one.description {
        return Ok(());
    }
    if !same_graph {
        add_published(change, one, workflow.published.unwrap_or_default() + 1).await?;
    }
    one.name.clone_into(&mut workflow.name);
    one.description.clone_into(&mut workflow.description);
    Ok(write(change, &mut workflow).await?)
}

impl Workflows for Database {
    fn list<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Workflow>> {
        Box::pin(async move {
            let after = after.unwrap_or_default();
            let rows = self.workflow_list(after, as_limit(limit)?).await?;
            rows.into_iter().map(Workflow::try_from).collect()
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> Answer<'a, Workflow> {
        Box::pin(self.workflow(id))
    }

    fn create<'a>(
        &'a self,
        command: Command,
        new: NewWorkflow<'a>,
        answer: Render<'a, Workflow>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let workflow = make(work.change(), new).await?;
            work.finish(answer(workflow)?).await
        })
    }

    fn update<'a>(&'a self, id: &'a str, expected: i64, edit: Edit<'a>) -> Answer<'a, Workflow> {
        Box::pin(async move {
            let mut change = self.change().await?;
            let mut workflow = lock_own(&mut change, id).await?;
            same_revision(expected, workflow.revision)?;
            if edit.archived == Some(true) && !given(&mut change, id).await?.is_empty() {
                return Err(Refusal::Conflict(ASSIGNED));
            }
            if let Some(name) = edit.name {
                name.clone_into(&mut workflow.name);
            }
            if let Some(description) = edit.description {
                description.clone_into(&mut workflow.description);
            }
            workflow.archived = edit.archived.unwrap_or(workflow.archived);
            write(&mut change, &mut workflow).await?;
            change.commit().await?;
            Ok(workflow)
        })
    }

    fn delete<'a>(&'a self, id: &'a str, expected: i64) -> Answer<'a, ()> {
        const DELETE: &str = "DELETE FROM workflows WHERE id = $1";
        Box::pin(async move {
            let mut change = self.change().await?;
            let workflow = lock_own(&mut change, id).await?;
            same_revision(expected, workflow.revision)?;
            if !given(&mut change, id).await?.is_empty() {
                return Err(Refusal::Conflict(ASSIGNED));
            }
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
    ) -> Answer<'a, Vec<Version>> {
        Box::pin(async move {
            self.workflow(id).await?;
            let before = before.unwrap_or(i64::MAX);
            let rows = self.version_list(id, before, as_limit(limit)?).await?;
            Ok(rows.into_iter().map(Version::from).collect())
        })
    }

    fn version<'a>(&'a self, id: &'a str, version: i64) -> Answer<'a, Version> {
        Box::pin(async move {
            let row: Option<VersionRow> = with_pool!(self, read, pool => {
                let get = sqlx::query_as(VERSION).bind(id).bind(version);
                get.fetch_optional(pool).await.map_err(StoreError::from)?
            });
            row.map(Version::from).ok_or(Refusal::NotFound)
        })
    }

    fn save_draft<'a>(
        &'a self,
        id: &'a str,
        expected: i64,
        graph: &'a str,
        note: &'a str,
    ) -> Answer<'a, Version> {
        Box::pin(async move {
            let mut change = self.change().await?;
            let draft = set_draft(&mut change, (id, expected), graph, note).await?;
            change.commit().await?;
            Ok(draft)
        })
    }

    fn publish<'a>(
        &'a self,
        command: Command,
        of: (&'a str, i64),
        check: Check<'a>,
        answer: Render<'a, Version>,
    ) -> Answer<'a, String> {
        Box::pin(async move {
            let mut work = match self.begin(command).await? {
                Begun::Again(answer) => return Ok(answer),
                Begun::First(work) => work,
            };
            let published = freeze(work.change(), of, check).await?;
            work.finish(answer(published)?).await
        })
    }

    fn mappings<'a>(&'a self, project: &'a str) -> Answer<'a, Mappings> {
        Box::pin(self.rows_of(project))
    }

    fn set_mappings<'a>(
        &'a self,
        project: &'a str,
        expected: i64,
        rows: &'a [Row],
    ) -> Answer<'a, Mappings> {
        Box::pin(self.set_rows(project, expected, rows))
    }
}
