use super::*;
use crate::{
    domain::{Checked, Project, Projects},
    store::{
        database::tests::Place,
        projects::{HAS_WORKFLOWS, tests::plain},
    },
};
use std::{collections::BTreeSet, time::Duration};

fn command(operation: &'static str, key: &str) -> Command {
    Command {
        operation,
        key: key.into(),
        digest: [0; 32],
    }
}

pub fn built_in(number: u32, graph: &str, runs_on: Option<Item>) -> BuiltIn {
    BuiltIn {
        id: format!("{number:028x}"),
        name: "Built in",
        description: "Comes with it",
        graph: graph.into(),
        checked: Checked {
            digest: format!("digest of {graph}"),
            runs_on,
        },
    }
}

/// A graph here names the profile that is after `profile:` in it.
fn names(graph: &str) -> Result<BTreeSet<String>, Refusal> {
    let id = graph.split_once("profile:").map(|(_, id)| id.to_owned());
    Ok(id.into_iter().collect())
}

/// The graphs here are words: a graph that has `item` in it runs on it.
fn check(graph: &str, there: &BTreeSet<String>) -> Result<Checked, Refusal> {
    if graph == "broken" || names(graph)? != *there {
        return Err(Refusal::Conflict("broken"));
    }
    let review = graph.contains("review");
    Ok(Checked {
        digest: format!("digest of {graph}"),
        runs_on: Some(if review {
            Item::PullRequest
        } else {
            Item::Issue
        }),
    })
}

async fn project(db: &Database, repository: &str) -> String {
    let answer = |project: Project| Ok(project.id);
    let command = command("createProject", repository);
    let made = Projects::create(db, command, repository, plain("{}"), &answer).await;
    made.unwrap()
}

/// Make a workflow, and save `graph` as its draft.
pub async fn workflow(db: &Database, key: &str, project: Option<&str>, graph: &str) -> String {
    let answer = |workflow: Workflow| Ok(workflow.id);
    let new = NewWorkflow {
        project,
        name: key,
        description: "",
        copy_of: &format!("{:028x}", 1),
    };
    let id = Workflows::create(db, command("createWorkflow", key), new, &answer).await;
    let id = id.unwrap();
    db.save_draft(&id, 1, graph, "").await.unwrap();
    id
}

pub async fn publish(db: &Database, key: &str, id: &str, version: i64) -> Result<String, Refusal> {
    let answer = |version: Version| Ok(version.published.unwrap().digest);
    let command = command("publishWorkflowVersion", key);
    let check = Check {
        profiles: &names,
        graph: &check,
    };
    db.publish(command, (id, version), check, &answer).await
}

fn row(item: Item, label: Option<&str>, workflow: &str) -> Row {
    Row {
        item,
        label: label.map(Into::into),
        workflow: workflow.into(),
    }
}

fn is_conflict<T>(result: &Result<T, Refusal>, why: &str) -> bool {
    matches!(result, Err(Refusal::Conflict(w)) if *w == why)
}

fn unfit<T>(result: &Result<T, Refusal>) -> Option<(Named, &'static str)> {
    match result {
        Err(Refusal::Unfit(named, why)) => Some((*named, *why)),
        _ => None,
    }
}

const ARCHIVED: Edit<'_> = Edit {
    name: None,
    description: None,
    archived: Some(true),
};

async fn get(db: &Database, id: &str) -> Workflow {
    Workflows::get(db, id).await.unwrap()
}

async fn brings_the_built_in_ones(db: &Database) {
    let first = [
        built_in(1, "one", Some(Item::Issue)),
        built_in(2, "two", None),
    ];
    for _ in 0..2 {
        db.bring_built_in(&first).await.unwrap();
    }
    let all = Workflows::list(db, None, 10).await.unwrap();
    let state: Vec<_> = all
        .iter()
        .map(|w| (w.published, w.runs_on, w.revision))
        .collect();
    assert_eq!(state, [(Some(1), Some(Item::Issue), 1), (Some(1), None, 1)]);
}

/// A new build has another graph for the first and another name for the second.
async fn brings_what_a_new_build_changed(db: &Database) {
    let mut second = built_in(2, "two", None);
    second.name = "Renamed";
    let next = [built_in(1, "one, later", Some(Item::Issue)), second];
    db.bring_built_in(&next).await.unwrap();
    let id = &next[0].id;
    let versions = db.versions(id, None, 10).await.unwrap();
    let graphs: Vec<_> = versions
        .iter()
        .map(|v| (v.version, v.graph.as_str()))
        .collect();
    assert_eq!(graphs, [(2, "one, later"), (1, "one")]);
    let renamed = get(db, &next[1].id).await;
    assert_eq!(
        (renamed.name.as_str(), renamed.published),
        ("Renamed", Some(1))
    );
}

async fn nobody_changes_a_built_in_one(db: &Database) {
    let id = &format!("{:028x}", 1);
    let edit = db.save_draft(id, 2, "mine", "").await;
    assert!(is_conflict(&edit, BUILT_IN));
    let gone = Workflows::delete(db, id, 2).await;
    assert!(is_conflict(&gone, BUILT_IN));
    let archived = Workflows::update(db, id, 2, ARCHIVED).await;
    assert!(is_conflict(&archived, BUILT_IN));
}

async fn a_published_version_stays(db: &Database) {
    let id = workflow(db, "stays", None, "first").await;
    let copied = db.version(&id, 1).await.unwrap();
    assert_eq!((copied.graph.as_str(), copied.published), ("first", None));
    assert_eq!(publish(db, "p1", &id, 1).await.unwrap(), "digest of first");
    let frozen = db.version(&id, 1).await.unwrap();

    // The same command again has its answer, another one does not.
    assert_eq!(publish(db, "p1", &id, 1).await.unwrap(), "digest of first");
    assert!(is_conflict(&publish(db, "p2", &id, 1).await, PUBLISHED));
    let missing = publish(db, "p3", &id, 7).await;
    assert!(matches!(missing, Err(Refusal::NotFound)));

    a_draft_follows_it(db, &id).await;
    assert_eq!(db.version(&id, 1).await.unwrap(), frozen);
    one_of_two_drafts_is_kept(db, &id).await;
    let older = db.versions(&id, Some(2), 10).await.unwrap();
    assert_eq!(older, [frozen]);
}

/// A draft after a published version is another one, and is saved over.
async fn a_draft_follows_it(db: &Database, id: &str) {
    let revision = get(db, id).await.revision;
    let late = db.save_draft(id, revision - 1, "late", "").await;
    assert!(matches!(late, Err(Refusal::Changed { current }) if current == revision));
    for (revision, graph) in [(revision, "second"), (revision + 1, "broken")] {
        let draft = db.save_draft(id, revision, graph, "why").await.unwrap();
        assert_eq!((draft.version, draft.graph.as_str()), (2, graph));
    }
    assert!(is_conflict(&publish(db, "p4", id, 2).await, "broken"));
    let now = get(db, id).await;
    assert_eq!((now.published, now.draft), (Some(1), Some(2)));
}

async fn one_of_two_drafts_is_kept(db: &Database, id: &str) {
    let now = get(db, id).await;
    let (one, two) = tokio::join!(
        db.save_draft(id, now.revision, "a", ""),
        db.save_draft(id, now.revision, "b", "")
    );
    assert!(one.is_ok() != two.is_ok());
    let versions = db.versions(id, None, 10).await.unwrap();
    assert_eq!(
        versions.iter().map(|v| v.version).collect::<Vec<_>>(),
        [2, 1]
    );
}

/// A workflow with a published version that runs on issues.
async fn working(db: &Database, key: &str, project: Option<&str>) -> String {
    let id = workflow(db, key, project, "work").await;
    publish(db, key, &id, 1).await.unwrap();
    id
}

async fn archived(db: &Database, key: &str) -> String {
    let id = working(db, key, None).await;
    let revision = get(db, &id).await.revision;
    Workflows::update(db, &id, revision, ARCHIVED)
        .await
        .unwrap();
    id
}

async fn a_row_has_a_workflow_that_fits(db: &Database, project: &str, other: &str) {
    let draft = &workflow(db, "draft", None, "work").await;
    let theirs = &working(db, "theirs", Some(other)).await;
    let old = &archived(db, "old").await;
    let (default, adopt) = (&format!("{:028x}", 1), &format!("{:028x}", 2));
    let only_adopts = "this workflow runs only on the pull requests that Amaru adopts";
    for (item, workflow, why) in [
        (Item::Issue, "00ff", "there is no such workflow"),
        (Item::Issue, draft, "this workflow has no published version"),
        (
            Item::Issue,
            theirs,
            "this workflow belongs to another project",
        ),
        (Item::Issue, old, "this workflow is archived"),
        (Item::Issue, adopt, only_adopts),
        (Item::PullRequest, default, Item::PullRequest.unsuited()),
    ] {
        let rows = [
            row(Item::Issue, None, default),
            row(item, Some("l"), workflow),
        ];
        let set = db.set_mappings(project, 1, &rows).await;
        assert_eq!(unfit(&set), Some((Named::Row(1), why)));
    }
    let none = db.mappings(project).await.unwrap();
    assert_eq!((none.revision, none.rows.len()), (1, 0));
    // The project that it belongs to can have it.
    let own = [row(Item::Issue, None, theirs)];
    db.set_mappings(other, 1, &own).await.unwrap();
}

/// The rows that give `id` the issues with one label, and what is left when it
/// has none.
async fn rows_are_replaced(db: &Database, project: &str, id: &str) -> Vec<Row> {
    let default = format!("{:028x}", 1);
    // In the order that they were given.
    let rows = vec![
        row(Item::Issue, Some("z"), id),
        row(Item::Issue, Some("a"), &default),
        row(Item::Issue, None, &default),
    ];
    let set = db.set_mappings(project, 1, &rows).await.unwrap();
    assert_eq!((set.revision, &set.rows), (2, &rows));
    assert_eq!(db.mappings(project).await.unwrap(), set);
    let late = db.set_mappings(project, 1, &[]).await;
    assert!(matches!(late, Err(Refusal::Changed { current: 2 })));
    rows
}

async fn an_assigned_workflow_keeps_its_items(db: &Database, project: &str) {
    let id = working(db, "mine", None).await;
    let rows = rows_are_replaced(db, project, &id).await;
    let revision = get(db, &id).await.revision;
    db.save_draft(&id, revision, "review", "").await.unwrap();
    assert!(is_conflict(&publish(db, "r2", &id, 2).await, OTHER_ITEMS));
    let deleted = Workflows::delete(db, &id, revision + 1).await;
    assert!(is_conflict(&deleted, ASSIGNED));
    let archived = Workflows::update(db, &id, revision + 1, ARCHIVED).await;
    assert!(is_conflict(&archived, ASSIGNED));

    db.set_mappings(project, 2, &rows[1..]).await.unwrap();
    assert_eq!(publish(db, "r2", &id, 2).await.unwrap(), "digest of review");
    Workflows::delete(db, &id, revision + 2).await.unwrap();
    assert!(matches!(db.version(&id, 1).await, Err(Refusal::NotFound)));
    let versions = db.versions(&id, None, 1).await;
    assert!(matches!(versions, Err(Refusal::NotFound)));
}

/// Of a row and a version that do not fit together, one is refused, whichever
/// comes first.
async fn a_row_and_a_version_agree(db: &Database, project: &str) {
    for n in 0..10 {
        let id = working(db, &format!("race {n}"), None).await;
        let revision = get(db, &id).await.revision;
        db.save_draft(&id, revision, "review", "").await.unwrap();
        let at = db.mappings(project).await.unwrap().revision;
        let rows = [row(Item::Issue, None, &id)];
        let key = format!("t{n}");
        let (set, published) = tokio::join!(
            db.set_mappings(project, at, &rows),
            publish(db, &key, &id, 2)
        );
        assert!(set.is_ok() != published.is_ok(), "{set:?} {published:?}");
    }
}

async fn a_project_with_workflows_stays(db: &Database, project: &str) {
    let deleted = Projects::delete(db, project, 1).await;
    assert!(is_conflict(&deleted, HAS_WORKFLOWS));
    let rows = db.mappings(project).await.unwrap();
    db.set_mappings(project, rows.revision, &[]).await.unwrap();
    let all = Workflows::list(db, None, 100).await.unwrap();
    for own in all.iter().filter(|w| w.project.as_deref() == Some(project)) {
        Workflows::delete(db, &own.id, own.revision).await.unwrap();
    }
    Projects::delete(db, project, 1).await.unwrap();
    assert!(matches!(db.mappings(project).await, Err(Refusal::NotFound)));
}

/// The deletion starts while the workflow is made, and waits for it.
async fn a_project_is_not_deleted_under_a_new_workflow(db: &Database) {
    let project = &project(db, "a/c").await;
    let mut change = db.change().await.unwrap();
    let new = NewWorkflow {
        project: Some(project),
        name: "Own",
        description: "",
        copy_of: &format!("{:028x}", 1),
    };
    make(&mut change, new).await.unwrap();
    let mut delete = Projects::delete(db, project, 1);
    let early = tokio::time::timeout(Duration::from_millis(300), &mut delete).await;
    assert!(early.is_err(), "it did not wait: {early:?}");
    change.commit().await.unwrap();
    let deleted = delete.await;
    assert!(is_conflict(&deleted, HAS_WORKFLOWS), "{deleted:?}");
}

/// Someone saves the draft between the look at its profiles and the lock on it.
/// PostgreSQL lets both go on; with SQLite the publication starts after the save.
async fn a_draft_that_changed_is_not_published(db: &Database) {
    let id = &workflow(db, "changed", None, "work").await;
    let mut change = db.change().await.unwrap();
    let both = matches!(change, Change::Postgres(_));
    let draft = set_draft(&mut change, (id, 2), "profile:0f", "");
    draft.await.unwrap();
    let mut publish = Box::pin(publish(db, "changed", id, 1));
    let early = tokio::time::timeout(Duration::from_millis(300), &mut publish).await;
    assert!(early.is_err(), "it did not wait: {early:?}");
    change.commit().await.unwrap();
    let published = publish.await;
    let why = if both { SAVED } else { "broken" };
    assert!(is_conflict(&published, why), "{published:?}");
}

/// What both databases have to do.
async fn keeps_workflows(place: Place) {
    let db = Box::pin(place.open(&[])).await.unwrap();
    Box::pin(brings_the_built_in_ones(&db)).await;
    Box::pin(brings_what_a_new_build_changed(&db)).await;
    nobody_changes_a_built_in_one(&db).await;
    a_published_version_stays(&db).await;
    let (project, other) = (project(&db, "a/a").await, project(&db, "a/b").await);
    a_row_has_a_workflow_that_fits(&db, &project, &other).await;
    an_assigned_workflow_keeps_its_items(&db, &project).await;
    a_row_and_a_version_agree(&db, &project).await;
    a_project_with_workflows_stays(&db, &other).await;
    a_project_is_not_deleted_under_a_new_workflow(&db).await;
    a_draft_that_changed_is_not_published(&db).await;
    db.close().await;
}

#[tokio::test]
async fn sqlite_keeps_workflows() {
    Box::pin(keeps_workflows(Place::sqlite())).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_workflows() {
    Box::pin(keeps_workflows(Place::postgres("workflows").await)).await;
}
