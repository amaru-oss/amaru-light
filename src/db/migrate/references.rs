//! Runtimes and projects with typed columns and ids of their own, and the
//! references to them as foreign keys (issue #269).
//!
//! Until here a runtime and a project were a JSON text each, and whatever
//! named one did so in free text: a profile its runtime, an account its
//! projects, a choice its agent. The daemon file could also define them, so a
//! name without a row here may still be adopted from the file after this ran.
//! Such a name gets a row that is not `defined`: the reference holds, and the
//! runtime or the project fills the row once it comes.

use crate::db::{
    agents::{self, Table},
    now,
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

/// `ON DELETE`: what a project or a profile is made of may not go while they
/// use it (RESTRICT). Neither may what an account is limited to: without the
/// row the account would be open to any project. A choice goes with either side
/// of it (CASCADE).
const TABLES: &str = "
ALTER TABLE runtimes RENAME TO old_runtimes;
ALTER TABLE projects RENAME TO old_projects;
ALTER TABLE account_projects RENAME TO old_account_projects;
ALTER TABLE agent_choices RENAME TO old_agent_choices;
CREATE TABLE runtimes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    defined INTEGER NOT NULL DEFAULT 1,
    driver TEXT,
    command TEXT,
    args TEXT,
    env TEXT,
    login TEXT,
    login_with_key TEXT,
    login_status TEXT,
    logout TEXT,
    setup TEXT,
    install TEXT,
    uninstall TEXT,
    endpoint TEXT,
    instructions TEXT REFERENCES resources (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CHECK (NOT defined OR (driver IS NOT NULL AND command IS NOT NULL))
);
CREATE TABLE projects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    repo TEXT NOT NULL UNIQUE COLLATE NOCASE,
    defined INTEGER NOT NULL DEFAULT 1,
    agent TEXT REFERENCES profiles (id) ON DELETE RESTRICT,
    reviewer TEXT REFERENCES profiles (id) ON DELETE RESTRICT,
    base_branch TEXT,
    fork TEXT,
    branch_prefix TEXT,
    delete_merged_branches INTEGER,
    jira TEXT,
    tickets_from TEXT,
    tickets_work TEXT,
    intake TEXT,
    step_timeout TEXT,
    idle_timeout TEXT,
    own_accounts_only INTEGER,
    checks TEXT,
    max_fix_rounds INTEGER,
    review TEXT,
    workspace TEXT,
    plan TEXT,
    effort TEXT,
    pr_review TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE account_projects (
    account_id TEXT REFERENCES accounts (id) ON DELETE CASCADE,
    runtime_id INTEGER REFERENCES runtimes (id) ON DELETE RESTRICT,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE RESTRICT,
    CHECK ((account_id IS NULL) <> (runtime_id IS NULL)),
    UNIQUE (account_id, project_id),
    UNIQUE (runtime_id, project_id)
);
CREATE INDEX account_projects_project ON account_projects (project_id);
CREATE TABLE agent_choices (
    ticket_id INTEGER UNIQUE REFERENCES tickets (id) ON DELETE CASCADE,
    project_id INTEGER UNIQUE REFERENCES projects (id) ON DELETE CASCADE,
    runtime_id INTEGER REFERENCES runtimes (id) ON DELETE CASCADE,
    profile_id TEXT REFERENCES profiles (id) ON DELETE CASCADE,
    at TEXT NOT NULL,
    CHECK ((ticket_id IS NULL) <> (project_id IS NULL)),
    CHECK ((runtime_id IS NULL) <> (profile_id IS NULL))
);
ALTER TABLE profiles ADD COLUMN runtime_id INTEGER REFERENCES runtimes (id) ON DELETE RESTRICT;
CREATE INDEX profiles_runtime ON profiles (runtime_id);
";

/// The rows that need no profile made for them. A stored runtime never had
/// `instructions`: that was a path only the daemon file could give.
const COPY: &str = "
INSERT INTO runtimes (name, driver, command, args, env, login, login_with_key, login_status,
                      logout, setup, install, uninstall, endpoint, created_at, updated_at)
SELECT name, json_extract(data, '$.driver'), json_extract(data, '$.command'),
       json_extract(data, '$.args'), json_extract(data, '$.env'), json_extract(data, '$.login'),
       json_extract(data, '$.login_with_key'), json_extract(data, '$.login_status'),
       json_extract(data, '$.logout'), json_extract(data, '$.setup'),
       json_extract(data, '$.install'), json_extract(data, '$.uninstall'),
       json_extract(data, '$.endpoint'), created_at, updated_at
FROM old_runtimes ORDER BY name;

INSERT OR IGNORE INTO runtimes (name, defined, created_at, updated_at)
SELECT name, 0, at, at FROM (
    SELECT runtime AS name, created_at AS at FROM profiles
    UNION ALL
    SELECT substr(account, 9), strftime('%Y-%m-%dT%H:%M:%SZ', 'now') FROM old_account_projects
        WHERE account LIKE 'default:%'
    UNION ALL
    SELECT agent, at FROM old_agent_choices WHERE agent NOT LIKE 'profile:%'
    UNION ALL
    SELECT json_extract(data, '$.agent'), created_at FROM old_projects
        WHERE json_extract(data, '$.agent') NOT LIKE 'profile:%'
    UNION ALL
    SELECT json_extract(data, '$.review.reviewer_agent'), created_at FROM old_projects
        WHERE json_extract(data, '$.review.reviewer_agent') NOT LIKE 'profile:%'
);
UPDATE profiles SET runtime_id = (SELECT id FROM runtimes WHERE name = profiles.runtime);
ALTER TABLE profiles DROP COLUMN runtime;

INSERT INTO projects (repo, base_branch, fork, branch_prefix, delete_merged_branches, jira,
                      tickets_from, tickets_work, intake, step_timeout, idle_timeout,
                      own_accounts_only, checks, max_fix_rounds, review, workspace, plan,
                      effort, pr_review, created_at, updated_at)
SELECT repo, json_extract(data, '$.base_branch'), json_extract(data, '$.fork'),
       json_extract(data, '$.branch_prefix'), json_extract(data, '$.delete_merged_branches'),
       json_extract(data, '$.jira'), json_extract(data, '$.tickets_from'),
       json_extract(data, '$.tickets_work'), json_extract(data, '$.intake'),
       json_extract(data, '$.step_timeout'), json_extract(data, '$.idle_timeout'),
       json_extract(data, '$.own_accounts_only'), json_extract(data, '$.checks'),
       json_extract(data, '$.max_fix_rounds'),
       json_remove(json_extract(data, '$.review'), '$.reviewer_agent'),
       json_extract(data, '$.workspace'), json_extract(data, '$.plan'),
       json_extract(data, '$.effort'), json_extract(data, '$.pr_review'), created_at, updated_at
FROM old_projects ORDER BY repo;

INSERT OR IGNORE INTO projects (repo, defined, created_at, updated_at)
SELECT repo, 0, at, at FROM (
    SELECT repo, strftime('%Y-%m-%dT%H:%M:%SZ', 'now') AS at FROM old_account_projects
    UNION ALL
    SELECT substr(scope, 9), at FROM old_agent_choices WHERE scope LIKE 'project:%'
);

INSERT OR IGNORE INTO account_projects (account_id, project_id)
SELECT a.id, p.id FROM old_account_projects o
JOIN accounts a ON a.id = o.account JOIN projects p ON p.repo = o.repo;
INSERT OR IGNORE INTO account_projects (runtime_id, project_id)
SELECT r.id, p.id FROM old_account_projects o
JOIN runtimes r ON 'default:' || r.name = o.account JOIN projects p ON p.repo = o.repo;

INSERT OR IGNORE INTO agent_choices (ticket_id, project_id, runtime_id, profile_id, at)
SELECT t.id, p.id, r.id, f.id, o.at FROM old_agent_choices o
LEFT JOIN tickets t ON 'ticket:' || t.id = o.scope
LEFT JOIN projects p ON 'project:' || p.repo = o.scope COLLATE NOCASE
LEFT JOIN runtimes r ON r.name = o.agent
LEFT JOIN profiles f ON 'profile:' || f.id = o.agent
WHERE (t.id IS NULL) <> (p.id IS NULL) AND (r.id IS NULL) <> (f.id IS NULL);
";

const DROP: &str = "
DROP TABLE old_runtimes;
DROP TABLE old_projects;
DROP TABLE old_account_projects;
DROP TABLE old_agent_choices;
";

pub(super) fn apply(c: &Connection) -> Result<()> {
    c.execute_batch(TABLES)?;
    c.execute_batch(COPY)?;
    // The profiles made below are of built-in roles.
    agents::add_built_in_roles(c)?;
    let projects: Vec<(String, Option<String>, Option<String>)> = c
        .prepare(
            "SELECT repo, json_extract(data, '$.agent'),
                    json_extract(data, '$.review.reviewer_agent') FROM old_projects",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (repo, agent, reviewer) in projects {
        let own = project_agent(c, &repo, agent.as_deref())?;
        let reviewer = match reviewer {
            None => None,
            same if same == agent => own.clone(),
            Some(key) => existing_or_made(c, &key, agents::REVIEWER)?.or_else(|| own.clone()),
        };
        c.execute(
            "UPDATE projects SET agent = ?2, reviewer = ?3 WHERE repo = ?1",
            params![repo, own, reviewer],
        )?;
    }
    c.execute_batch(DROP)?;
    Ok(())
}

/// The profile a project's `agent` becomes. A deleted profile could stay
/// named there while another agent was chosen for the project: that one is
/// taken then, else a runtime's, so that the project keeps working.
fn project_agent(c: &Connection, repo: &str, agent: Option<&str>) -> Result<Option<String>> {
    let own = match agent {
        Some(key) => existing_or_made(c, key, agents::ENGINEER)?,
        None => None,
    };
    if own.is_some() {
        return Ok(own);
    }
    let chosen: Option<String> = c
        .query_row(
            "SELECT agent FROM old_agent_choices WHERE scope = 'project:' || lower(?1)",
            [repo],
            |r| r.get(0),
        )
        .optional()?;
    let runtime = "SELECT name FROM runtimes WHERE defined ORDER BY name LIMIT 1";
    let first: Option<String> = c.query_row(runtime, [], |r| r.get(0)).optional()?;
    for key in [chosen, first].into_iter().flatten() {
        if let Some(id) = existing_or_made(c, &key, agents::ENGINEER)? {
            crate::scheduler::log(&format!(
                "{repo}: its agent {} is gone; it has profile {id} now",
                agent.unwrap_or("(none)")
            ));
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// The profile `key` names, or one that runs the runtime it names; `None` for
/// a profile that is gone.
fn existing_or_made(c: &Connection, key: &str, role: &str) -> Result<Option<String>> {
    if let Some(id) = key.strip_prefix(crate::agents::PROFILE_PREFIX) {
        let found = "SELECT id FROM profiles WHERE id = ?1";
        return Ok(c.query_row(found, [id], |r| r.get(0)).optional()?);
    }
    let runtime: i64 = c.query_row("SELECT id FROM runtimes WHERE name = ?1", [key], |r| {
        r.get(0)
    })?;
    if let Some(key) = agents::plain_profile(c, key, role)? {
        return Ok(key
            .strip_prefix(crate::agents::PROFILE_PREFIX)
            .map(String::from));
    }
    let name = agents::plain_name(key, role);
    let id = agents::unique_id(c, Table::Profiles, &crate::agents::slug(&name))?;
    c.execute(
        "INSERT INTO profiles (id, name, role_id, runtime_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![id, name, role, runtime, now()],
    )?;
    Ok(Some(id))
}

#[cfg(test)]
mod tests;
