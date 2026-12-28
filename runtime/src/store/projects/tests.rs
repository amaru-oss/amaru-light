use super::*;
use crate::store::database::tests::Place;

fn command(key: &str) -> Command {
    Command {
        operation: "createProject",
        key: key.into(),
        digest: [0; 32],
    }
}

async fn create(db: &Database, key: &str, repository: &str) -> Result<String, Refusal> {
    let answer = |project: Project| Ok(project.id);
    let created = Projects::create(db, command(key), repository, plain("{}"), &answer).await;
    // The ids of one millisecond have no order.
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    created
}

fn is_changed<T>(result: &Result<T, Refusal>, current: i64) -> bool {
    matches!(result, Err(Refusal::Changed { current: now }) if *now == current)
}

async fn makes_one_for_a_repository(db: &Database) -> String {
    let first = create(db, "a", "acme/app").await.unwrap();
    assert_eq!(create(db, "a", "acme/app").await.unwrap(), first);
    for taken in ["acme/app", "Acme/App"] {
        let again = create(db, "b", taken).await;
        assert!(matches!(again, Err(Refusal::Conflict(_))), "{taken}");
    }
    // The refused command left its key free.
    let second = create(db, "b", "acme/other").await.unwrap();
    let all = db.list(None, 10).await.unwrap();
    let ids: Vec<&String> = all.iter().map(|p| &p.id).collect();
    assert_eq!(ids, [&first, &second]);
    let rest = db.list(Some(&first), 1).await.unwrap();
    assert_eq!(rest[0].id, second);
    first
}

async fn gives_one_of_two_edits_a_conflict(db: &Database, id: &str) {
    let (one, two) = tokio::join!(
        db.update(id, 1, plain("[1]")),
        db.update(id, 1, plain("[2]"))
    );
    let (kept, refused) = if one.is_ok() { (one, two) } else { (two, one) };
    let kept = kept.unwrap();
    assert!(is_changed(&refused, 2));
    assert_eq!(kept.revision, 2);
    assert!(kept.updated_at > kept.created_at);
    assert_eq!(db.get(id).await.unwrap(), kept);
}

async fn deletes_only_what_was_read(db: &Database, id: &str) {
    assert!(is_changed(&db.delete(id, 1).await, 2));
    db.delete(id, 2).await.unwrap();
    assert!(matches!(db.get(id).await, Err(Refusal::NotFound)));
    assert!(matches!(db.delete(id, 2).await, Err(Refusal::NotFound)));
    let gone = db.update(id, 2, plain("{}")).await;
    assert!(matches!(gone, Err(Refusal::NotFound)));
    // The repository is free again.
    create(db, "c", "acme/app").await.unwrap();
}

async fn has_one_policy(db: &Database) {
    let first = db.policy().await.unwrap();
    assert_eq!((first.revision, first.values.as_str()), (1, "{}"));
    let (one, two) = tokio::join!(db.set_policy(1, "[1]"), db.set_policy(1, "[2]"));
    let (kept, refused) = if one.is_ok() { (one, two) } else { (two, one) };
    assert!(is_changed(&refused, 2));
    assert_eq!(db.policy().await.unwrap(), kept.unwrap());
}

/// What both databases have to do.
async fn keeps_projects(place: Place) {
    let db = Box::pin(place.open(&[])).await.unwrap();
    let id = makes_one_for_a_repository(&db).await;
    gives_one_of_two_edits_a_conflict(&db, &id).await;
    deletes_only_what_was_read(&db, &id).await;
    has_one_policy(&db).await;
    db.close().await;
}

#[tokio::test]
async fn sqlite_keeps_projects() {
    keeps_projects(Place::sqlite()).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_projects() {
    keeps_projects(Place::postgres("projects").await).await;
}

/// Settings that name nothing.
pub const fn plain(json: &str) -> ProjectText<'_> {
    ProjectText {
        json,
        profiles: &[],
        own_accounts: false,
    }
}
