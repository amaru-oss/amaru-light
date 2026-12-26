use crate::db::{AgentScope, SCHEMA, Store, migrate::migrate_to};
use rusqlite::Connection;
use std::path::Path;

/// Rows of version 15. The daemon file defines `filed`, which only references
/// name here, and `me/filed`.
const ROWS: &str = r#"
        INSERT INTO roles (id, name, builtin, data, created_at, updated_at)
            VALUES ('qa', 'QA', 0, '{"name":"QA"}', '', '');
        INSERT INTO accounts (id, name, driver, method, created_at)
            VALUES ('work', 'Work', 'claude', 'browser', '');
        INSERT INTO runtimes (name, data, created_at, updated_at) VALUES
            ('claude', '{"driver":"claude","command":"/opt/claude","args":["-v"],"env":{"A":"b"},
                         "login":[],"setup":[["plugin","x"]]}', '2026-01-01', '2026-01-02');
        INSERT INTO profiles (id, name, role_id, runtime, model, account_id, created_at, updated_at)
            VALUES ('eng', 'Eng', 'qa', 'claude', 'opus', 'work', '', ''),
                   ('far', 'Far', 'qa', 'filed', NULL, NULL, '', '');
        INSERT INTO projects (repo, data, created_at, updated_at) VALUES
            ('Me/App', '{"repo":"Me/App","agent":"claude","base_branch":"dev",
                "delete_merged_branches":false,"intake":{"labels":["amaru"]},"max_fix_rounds":5,
                "review":{"self":"other_agent","reviewer_agent":"filed","reviewers":["me"]}}',
                '2026-01-01', '2026-01-02'),
            ('me/prof', '{"repo":"me/prof","agent":"profile:eng","intake":{"labels":["a"]},
                "review":{"self":"same_agent","reviewer_agent":"profile:eng"}}', '', ''),
            ('me/lost', '{"repo":"me/lost","agent":"profile:gone","intake":{"labels":["a"]}}',
                '', '');
        INSERT INTO account_projects (account, repo) VALUES
            ('work', 'me/app'), ('work', 'me/filed'), ('default:filed', 'me/prof'),
            ('deleted', 'me/app');
        INSERT INTO tickets (id, repo, number, state, data, created_at, updated_at)
            VALUES (7, 'me/app', 1, 'QUEUED', '{}', '', '');
        INSERT INTO agent_choices (scope, agent, at) VALUES
            ('ticket:7', 'profile:eng', ''), ('project:me/app', 'filed', ''),
            ('project:me/lost', 'profile:eng', ''), ('ticket:99', 'claude', ''),
            ('project:me/prof', 'profile:gone', '');
        "#;

/// A store of version 15, before runtimes and projects had ids.
fn at_15(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    migrate_to(&conn, 15).unwrap();
    conn.execute_batch(ROWS).unwrap();
}

fn migrated() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("amaru.db");
    at_15(&path);
    let store = Store::open(&path).unwrap();
    (dir, store)
}

#[test]
fn runtimes_and_projects_keep_their_settings() {
    let (_dir, store) = migrated();
    // What only a reference names is no runtime or project yet.
    let runtimes = store.runtimes().unwrap();
    assert_eq!(runtimes.keys().collect::<Vec<_>>(), ["claude"]);
    let claude = &runtimes["claude"];
    assert_eq!(claude.command, "/opt/claude");
    assert_eq!(
        (claude.args.join(" "), &*claude.env["A"]),
        ("-v".into(), "b")
    );
    assert_eq!(claude.login.as_deref(), Some(&[][..]));
    assert_eq!(claude.setup, [["plugin", "x"]]);
    let projects = store.projects().unwrap();
    assert_eq!(projects.len(), 3);
    let app = store.project("me/app").unwrap().unwrap();
    assert_eq!((&*app.repo, &*app.base_branch), ("Me/App", "dev"));
    assert!(!app.delete_merged_branches);
    assert_eq!(
        (app.max_fix_rounds, &app.intake.labels[..]),
        (5, &["amaru".to_owned()][..])
    );
    assert_eq!(app.review.reviewers, ["me"]);
}

#[test]
fn a_projects_agents_become_profiles() {
    let (_dir, store) = migrated();
    let agents = |repo: &str| {
        let p = store.project(repo).unwrap().unwrap();
        (p.agent, p.review.reviewer_agent)
    };
    let (agent, reviewer) = agents("me/app");
    assert_eq!(agent, "profile:claude");
    let made = store.profile("claude").unwrap().unwrap();
    assert_eq!(
        (&*made.runtime, &*made.role),
        ("claude", "senior-software-engineer")
    );
    let reviewer = reviewer.unwrap();
    let made = store.profile(reviewer.trim_start_matches("profile:"));
    let made = made.unwrap().unwrap();
    assert_eq!((&*made.runtime, &*made.role), ("filed", "code-reviewer"));
    let eng = "profile:eng".to_owned();
    assert_eq!(agents("me/prof"), (eng.clone(), Some(eng.clone())));
    // Its agent was gone, so it takes the one that was chosen for it.
    assert_eq!(agents("me/lost"), (eng, None));
}

#[test]
fn accounts_and_choices_keep_what_they_name() {
    let (_dir, store) = migrated();
    assert_eq!(
        store.account_projects("work").unwrap(),
        ["Me/App", "me/filed"]
    );
    assert_eq!(
        store.account_projects("default:filed").unwrap(),
        ["me/prof"]
    );
    assert_eq!(store.profile("far").unwrap().unwrap().runtime, "filed");
    let chosen = |scope| store.chosen_agent(&scope).unwrap();
    assert_eq!(
        chosen(AgentScope::Ticket(7)).as_deref(),
        Some("profile:eng")
    );
    let project = |repo: &str| chosen(AgentScope::Project(repo.into()));
    assert_eq!(project("ME/app").as_deref(), Some("filed"));
    // The profile was deleted before.
    assert_eq!(project("me/prof"), None);
    // The daemon file's runtime fills the row the references hold.
    let filed = crate::settings::AgentSettings::bare(crate::settings::DriverKind::Claude, "c");
    store.save_runtime("filed", &filed).unwrap();
    assert_eq!(
        store.account_projects("default:filed").unwrap(),
        ["me/prof"]
    );
    assert_eq!(store.runtimes().unwrap()["filed"], filed);
    let broken = store.with(|c| {
        let mut stmt = c.prepare("PRAGMA foreign_key_check")?;
        Ok(stmt.exists([])?)
    });
    assert!(!broken.unwrap(), "a dangling reference");
}
