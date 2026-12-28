use super::{resources::IN_USE, roles::BUILT_IN};
use crate::{
    domain::{Command, Named, NewResource, Refusal, ResourceEdit, Resources, RoleText, Roles},
    store::{Database, database::tests::Place},
};

fn command(operation: &'static str, key: &str) -> Command {
    Command {
        operation,
        key: key.into(),
        digest: [0; 32],
    }
}

async fn resource(db: &Database, key: &str) -> Result<String, Refusal> {
    let new = NewResource {
        kind: "skill",
        name: key,
        description: "",
        content: "First.",
        source: None,
    };
    let command = command("createResource", key);
    Resources::create(db, command, new, &|made| Ok(made.id)).await
}

fn role(resources: &[String]) -> RoleText<'_> {
    RoleText {
        json: "{}",
        resources,
    }
}

const SECOND: ResourceEdit<'_> = ResourceEdit {
    name: None,
    description: None,
    content: "Second.",
    source: None,
    note: None,
};

fn is_conflict<T>(result: &Result<T, Refusal>, why: &str) -> bool {
    matches!(result, Err(Refusal::Conflict(found)) if *found == why)
}

async fn a_resource_changes_at_its_revision(db: &Database) {
    let id = &resource(db, "changes").await.unwrap();
    assert_eq!(&resource(db, "changes").await.unwrap(), id);
    let two = tokio::join!(
        Resources::update(db, id, 1, SECOND),
        Resources::update(db, id, 1, SECOND),
    );
    let late = match two {
        (Ok(_), late) | (late, Ok(_)) => late,
        both => unreachable!("{both:?}"),
    };
    assert!(matches!(late, Err(Refusal::Changed { current: 2 })));
    let now = Resources::get(db, id).await.unwrap();
    assert_eq!((now.revision, now.current.version), (2, 2));
    // The digest that `printf Second. | sha256sum` has.
    assert_eq!(
        now.current.digest,
        "sha256:1e8bbbab2a0b0e51cce5a6867182b081c60b35e2512744847021b624729a8218"
    );
    let versions = db.versions(id, None, 10).await.unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0], now.current);

    let old = Resources::delete(db, id, 1).await;
    assert!(matches!(old, Err(Refusal::Changed { current: 2 })));
    Resources::delete(db, id, 2).await.unwrap();
    let gone = Resources::update(db, id, 2, SECOND).await;
    assert!(matches!(gone, Err(Refusal::NotFound)));
    let gone = db.versions(id, None, 10).await;
    assert!(matches!(gone, Err(Refusal::NotFound)));
}

async fn a_built_in_role_changes_and_stays(db: &Database) {
    let id = &format!("{:028x}", 1);
    let changed = Roles::update(db, id, 1, role(&[])).await.unwrap();
    assert_eq!((changed.builtin, changed.revision), (true, 2));
    let now = Roles::get(db, id).await.unwrap();
    assert_eq!((now.revision, now.text.as_str()), (2, "{}"));
    assert!(is_conflict(&Roles::delete(db, id, 2).await, BUILT_IN));
}

async fn a_role_keeps_its_resources(db: &Database) {
    let both = [
        resource(db, "one").await.unwrap(),
        resource(db, "two").await.unwrap(),
    ];
    let answer = |made: crate::domain::Role| Ok(made.id);
    let id = Roles::create(db, command("createRole", "k"), role(&both), &answer).await;
    let id = &id.unwrap();
    assert!(is_conflict(
        &Resources::delete(db, &both[1], 1).await,
        IN_USE
    ));
    let old = Roles::update(db, id, 2, role(&[])).await;
    assert!(matches!(old, Err(Refusal::Changed { current: 1 })));
    Roles::update(db, id, 1, role(&both[..1])).await.unwrap();
    Resources::delete(db, &both[1], 1).await.unwrap();

    // One that is refused changes nothing.
    let lost = Roles::update(db, id, 2, role(&both)).await;
    assert!(matches!(lost, Err(Refusal::Unfit(Named::Resource(1), _))));
    assert!(is_conflict(
        &Resources::delete(db, &both[0], 1).await,
        IN_USE
    ));
    Roles::delete(db, id, 2).await.unwrap();
    Resources::delete(db, &both[0], 1).await.unwrap();
}

/// Of a role that takes a resource and the deletion of it, one is refused.
async fn a_role_and_a_resource_agree(db: &Database) {
    let id = &format!("{:028x}", 2);
    for revision in 1..=10 {
        let resources = &[resource(db, &format!("race {revision}")).await.unwrap()];
        let (taken, deleted) = tokio::join!(
            Roles::update(db, id, revision, role(resources)),
            Resources::delete(db, &resources[0], 1),
        );
        if deleted.is_ok() {
            assert!(matches!(taken, Err(Refusal::Unfit(Named::Resource(0), _))));
            Roles::update(db, id, revision, role(&[])).await.unwrap();
        } else {
            assert!(is_conflict(&deleted, IN_USE));
            assert_eq!(taken.unwrap().revision, revision + 1);
        }
    }
}

async fn keeps_agents(place: Place) {
    let db = Box::pin(place.open(&[])).await.unwrap();
    a_resource_changes_at_its_revision(&db).await;
    a_built_in_role_changes_and_stays(&db).await;
    a_role_keeps_its_resources(&db).await;
    a_role_and_a_resource_agree(&db).await;
    db.close().await;
}

#[tokio::test]
async fn sqlite_keeps_agents() {
    Box::pin(keeps_agents(Place::sqlite())).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_agents() {
    Box::pin(keeps_agents(Place::postgres("agents").await)).await;
}
