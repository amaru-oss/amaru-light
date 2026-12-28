use super::{
    accounts, drivers, drivers::HAS_ACCOUNTS, profiles, resources, resources::IN_USE, roles,
    roles::BUILT_IN,
};
use crate::{
    domain::{
        AccountEdit, Accounts, AgentDrivers, Answer, Choice, Command, DriverSettings, Named,
        NewAccount, NewResource, ProfileText, ProfileUse, Profiles, ProjectText, Projects, Refusal,
        ResourceEdit, Resources, RoleText, Roles,
    },
    store::{
        Database,
        database::tests::Place,
        projects::{self, tests::plain},
        workflows::tests::{built_in, publish, workflow},
    },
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

async fn driver(db: &Database, name: &str) -> String {
    let settings = DriverSettings {
        kind: "codex",
        json: "{}",
    };
    let command = command("createAgentDriver", name);
    let made = AgentDrivers::create(db, command, name, settings, &|made| Ok(made.id)).await;
    made.unwrap()
}

async fn account(
    db: &Database,
    key: &str,
    driver: &str,
    projects: &[String],
) -> Result<String, Refusal> {
    let new = NewAccount {
        driver,
        name: key,
        method: "browser",
        projects,
    };
    Accounts::create(db, command("createAccount", key), new, &|made| Ok(made.id)).await
}

/// Of an account that takes a driver and the deletion of it, one is refused.
async fn an_account_and_a_driver_agree(db: &Database) {
    for round in 1..=10 {
        let name = &format!("driver-{round}");
        let id = &driver(db, name).await;
        let (made, deleted) =
            tokio::join!(account(db, name, id, &[]), AgentDrivers::delete(db, id, 1));
        match made {
            Ok(_) => assert!(is_conflict(&deleted, HAS_ACCOUNTS), "{deleted:?}"),
            Err(refusal) => {
                assert!(
                    matches!(refusal, Refusal::Unfit(Named::Driver, _)),
                    "{refusal:?}"
                );
                deleted.unwrap();
            }
        }
    }
}

/// Of an account that is only for a project and the deletion of it, one is
/// refused: no account is left without its last project.
async fn an_account_and_a_project_agree(db: &Database) {
    let driver = &driver(db, "limited").await;
    for round in 1..=10 {
        let name = &format!("me/limited-{round}");
        let command = command("createProject", name);
        let project = Projects::create(db, command, name, plain("{}"), &|made| Ok(made.id)).await;
        let only = &[project.unwrap()];
        let (made, deleted) = tokio::join!(
            account(db, name, driver, only),
            Projects::delete(db, &only[0], 1)
        );
        match made {
            Ok(id) => {
                let why = projects::HAS_ACCOUNTS;
                assert!(is_conflict(&deleted, why), "{deleted:?}");
                assert_eq!(Accounts::get(db, &id).await.unwrap().projects, only);
            }
            Err(refusal) => {
                let refused = matches!(refusal, Refusal::Unfit(Named::OnlyProject(0), _));
                assert!(refused, "{refusal:?}");
                deleted.unwrap();
            }
        }
    }
}

/// Without its projects, an account would look like one for any project.
async fn an_account_is_read_with_its_projects(db: &Database) {
    let driver = &driver(db, "read").await;
    let command = command("createProject", "me/read");
    let project = Projects::create(db, command, "me/read", plain("{}"), &|made| Ok(made.id)).await;
    let only = &[project.unwrap()];
    for round in 1..=50 {
        let made = account(db, &format!("read {round}"), driver, only).await;
        let id = &made.unwrap();
        let (one, all, deleted) = tokio::join!(
            Accounts::get(db, id),
            Accounts::list(db, None, 200),
            Accounts::delete(db, id, 1)
        );
        deleted.unwrap();
        let all = all.unwrap();
        for found in one.iter().chain(all.iter().filter(|one| one.id == *id)) {
            assert_eq!(found.projects, only, "round {round}");
        }
    }
}

async fn project(db: &Database, name: &str) -> String {
    let command = command("createProject", name);
    let made = Projects::create(db, command, name, plain("{}"), &|made| Ok(made.id)).await;
    made.unwrap()
}

/// The records that a profile names.
struct Parts {
    role: String,
    driver: String,
    account: Option<String>,
    choice: Choice,
    project: String,
}

impl Parts {
    async fn new(db: &Database, key: &str) -> Self {
        let made = command("createRole", key);
        let made = Roles::create(db, made, role(&[]), &|made| Ok(made.id)).await;
        let driver = driver(db, key).await;
        let account = account(db, key, &driver, &[]).await.unwrap();
        let project = project(db, &format!("me/{key}")).await;
        Self {
            role: made.unwrap(),
            driver,
            account: Some(account),
            choice: Choice {
                resource: resource(db, key).await.unwrap(),
                project: Some(project.clone()),
            },
            project,
        }
    }

    async fn profile(&self, db: &Database, key: &str) -> Result<String, Refusal> {
        let text = ProfileText {
            json: "{}",
            role: &self.role,
            driver: &self.driver,
            account: self.account.as_deref(),
            resources: std::slice::from_ref(&self.choice),
        };
        let command = command("createProfile", key);
        Profiles::create(db, command, text, &|made| Ok(made.id)).await
    }
}

/// Of a profile that takes a record and the deletion of it, one is refused.
async fn one_wins(
    db: &Database,
    (parts, key): (&Parts, &str),
    delete: Answer<'_, ()>,
    (named, why): (Named, &'static str),
) {
    let (made, deleted) = tokio::join!(parts.profile(db, key), delete);
    match made {
        Ok(_) => assert!(is_conflict(&deleted, why), "{named:?}: {deleted:?}"),
        Err(Refusal::Unfit(found, _)) => {
            assert_eq!(found, named);
            deleted.unwrap();
        }
        Err(other) => unreachable!("{named:?}: {other:?}"),
    }
}

async fn a_profile_and_what_it_names_agree(db: &Database) {
    for round in 0..10 {
        let key = &format!("of-role-{round}");
        let parts = &Parts::new(db, key).await;
        let delete = Roles::delete(db, &parts.role, 1);
        one_wins(db, (parts, key), delete, (Named::Role, roles::IN_USE)).await;

        let key = &format!("of-account-{round}");
        let parts = &Parts::new(db, key).await;
        let account = parts.account.as_deref().unwrap();
        let delete = Accounts::delete(db, account, 1);
        let expected = (Named::Account, accounts::IN_USE);
        one_wins(db, (parts, key), delete, expected).await;

        // A driver with an account is not deleted anyway.
        let key = &format!("of-driver-{round}");
        let parts = &mut Parts::new(db, key).await;
        let account = parts.account.take().unwrap();
        Accounts::delete(db, &account, 1).await.unwrap();
        let delete = AgentDrivers::delete(db, &parts.driver, 1);
        let expected = (Named::Driver, drivers::IN_USE);
        one_wins(db, (parts, key), delete, expected).await;
    }
}

async fn a_profile_and_its_choices_agree(db: &Database) {
    for round in 0..10 {
        let key = &format!("of-resource-{round}");
        let parts = &Parts::new(db, key).await;
        let delete = Resources::delete(db, &parts.choice.resource, 1);
        let expected = (Named::Chosen(0), resources::CHOSEN);
        one_wins(db, (parts, key), delete, expected).await;

        let key = &format!("of-project-{round}");
        let parts = &Parts::new(db, key).await;
        let delete = Projects::delete(db, &parts.project, 1);
        let expected = (Named::ChosenFor(0), projects::HAS_PROFILES);
        one_wins(db, (parts, key), delete, expected).await;
    }
}

fn names(profile: &str) -> [(ProfileUse, String); 1] {
    [(ProfileUse::Default, profile.to_owned())]
}

/// Of a project that names a profile and the deletion of the profile, one is
/// refused.
async fn a_project_and_its_profile_agree(db: &Database) {
    for round in 0..10 {
        let key = &format!("named-{round}");
        let profile = &Parts::new(db, key).await.profile(db, key).await.unwrap();
        let text = ProjectText {
            profiles: &names(profile),
            ..plain("{}")
        };
        let name = format!("me/names-{round}");
        let create = command("createProject", &name);
        let (made, deleted) = tokio::join!(
            Projects::create(db, create, &name, text, &|made| Ok(made.id)),
            Profiles::delete(db, profile, 1)
        );
        if made.is_ok() {
            let why = profiles::HAS_PROJECTS;
            assert!(is_conflict(&deleted, why), "{deleted:?}");
        } else {
            let place = Named::Profile(ProfileUse::Default);
            assert!(matches!(made, Err(Refusal::Unfit(found, _)) if found == place));
            deleted.unwrap();
        }
    }
}

/// The same for a version that is published.
async fn a_version_and_its_profile_agree(db: &Database) {
    db.bring_built_in(&[built_in(1, "issue", None)])
        .await
        .unwrap();
    for round in 0..10 {
        let key = &format!("published-{round}");
        let profile = &Parts::new(db, key).await.profile(db, key).await.unwrap();
        let id = &workflow(db, key, None, &format!("profile:{profile}")).await;
        let (made, deleted) =
            tokio::join!(publish(db, key, id, 1), Profiles::delete(db, profile, 1));
        if made.is_ok() {
            let why = profiles::HAS_WORKFLOWS;
            assert!(is_conflict(&deleted, why), "{deleted:?}");
        } else {
            assert!(is_conflict(&made, "broken"), "{made:?}");
            deleted.unwrap();
        }
    }
}

/// Of a project that names a profile and a change that takes the account of the
/// profile away from it, one is refused.
async fn an_account_and_its_use_agree(db: &Database) {
    let other = &[project(db, "me/elsewhere").await];
    let only_other = AccountEdit {
        name: None,
        projects: Some(other),
    };
    for round in 0..10 {
        let key = &format!("used-{round}");
        let parts = Parts::new(db, key).await;
        let named = &names(&parts.profile(db, key).await.unwrap());
        let text = ProjectText {
            profiles: named,
            ..plain("{}")
        };
        let (changed, limited) = tokio::join!(
            Projects::update(db, &parts.project, 1, text),
            Accounts::update(db, parts.account.as_deref().unwrap(), 1, only_other)
        );
        if changed.is_ok() {
            assert!(is_conflict(&limited, accounts::NEEDED), "{limited:?}");
        } else {
            assert!(matches!(changed, Err(Refusal::Unfit(Named::Profile(_), _))));
            limited.unwrap();
        }
    }
}

async fn keeps_agents(place: Place) {
    let db = Box::pin(place.open(&[])).await.unwrap();
    a_resource_changes_at_its_revision(&db).await;
    a_built_in_role_changes_and_stays(&db).await;
    a_role_keeps_its_resources(&db).await;
    a_role_and_a_resource_agree(&db).await;
    an_account_and_a_driver_agree(&db).await;
    an_account_and_a_project_agree(&db).await;
    an_account_is_read_with_its_projects(&db).await;
    a_profile_and_what_it_names_agree(&db).await;
    a_profile_and_its_choices_agree(&db).await;
    a_project_and_its_profile_agree(&db).await;
    Box::pin(a_version_and_its_profile_agree(&db)).await;
    an_account_and_its_use_agree(&db).await;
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
