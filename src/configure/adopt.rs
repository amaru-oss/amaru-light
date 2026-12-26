//! Taking what the daemon file still declares into the database.
//!
//! This is for the one release in which the file may still declare runtimes,
//! projects and policy keys (see `crate::settings::Declared`). Each is stored
//! once, when the database has none of its name. After that the database wins:
//! an entry the file declares differently is reported, and one deleted on the
//! web page does not come back.

use super::transfer::{RuntimeEntry, same_project};
use crate::{
    db::{Adopted, Store},
    scheduler::log,
    settings::{Declared, Policy, ProjectSettings, SelfReview, Settings},
};
use anyhow::Result;
use std::path::Path;

/// What became of one declared entry.
enum Outcome {
    Stored,
    /// The database has the same, or had it and it was deleted since.
    Kept,
    Differs,
}

/// What became of each declared entry, as a person finds it in the file.
type Said = Vec<(String, Result<Outcome>)>;

/// Store what `file` declares and the database lacks. What the database has
/// differently, or cannot take, is added to the problems the page shows.
pub fn adopt(store: &Store, file: &mut Settings) -> Result<()> {
    if file.declared.is_empty() {
        return Ok(());
    }
    let said = store.together(|| adopt_all(store, &file.declared, &file.base_dir))?;
    for (what, outcome) in said {
        match outcome {
            Ok(Outcome::Stored) => log(&format!("settings: {what} moved into the database")),
            Ok(Outcome::Kept) => {}
            Ok(Outcome::Differs) => file.sources.problems.push(format!(
                "{what}: the daemon file declares it differently; the stored settings are used"
            )),
            Err(e) => file
                .sources
                .problems
                .push(format!("{what}: not taken from the daemon file: {e:#}")),
        }
    }
    Ok(())
}

/// Take each entry on its own: one that cannot be taken leaves the others.
/// `dir` is the daemon file's.
fn adopt_all(store: &Store, declared: &Declared, dir: &Path) -> Result<Said> {
    let before = store.adopted()?;
    let mut seen = before.clone();
    let mut said = Said::new();
    for (name, runtime) in &declared.runtimes {
        let known = before.runtimes.contains(name);
        let outcome = store.together(|| {
            let entry = RuntimeEntry::from_file(runtime, dir)?;
            adopt_runtime(store, name, &entry, known)
        });
        if outcome.is_ok() {
            seen.runtimes.insert(name.clone());
        }
        said.push((format!("runtime {name}"), outcome));
    }
    for project in &declared.projects {
        let repo = project.repo.to_lowercase();
        let known = before.projects.contains(&repo);
        let outcome = store.together(|| adopt_project(store, project, known));
        if outcome.is_ok() {
            seen.projects.insert(repo);
        }
        said.push((format!("project {}", project.repo), outcome));
    }
    adopt_policy(store, declared, &mut seen, &mut said)?;
    if seen != before {
        store.save_adopted(&seen)?;
    }
    Ok(said)
}

/// What to say of a file that still declares entries, for one release.
pub fn deprecation(file: &Settings) -> Option<String> {
    let declared = &file.sources.declared;
    let path = file.sources.file.as_ref()?;
    (!declared.is_empty()).then(|| {
        format!(
            "{} still declares {}. The database holds them now: remove them from the file. \
             The next release refuses them; `amaru config apply` takes such settings from a file.",
            path.display(),
            declared.join(", ")
        )
    })
}

fn adopt_runtime(store: &Store, name: &str, entry: &RuntimeEntry, known: bool) -> Result<Outcome> {
    match store.runtimes()?.get(name) {
        Some(stored) if entry.is(store, stored)? => Ok(Outcome::Kept),
        Some(_) => Ok(Outcome::Differs),
        None if known => Ok(Outcome::Kept),
        None => {
            entry.save(store, name, None)?;
            Ok(Outcome::Stored)
        }
    }
}

fn adopt_project(store: &Store, project: &ProjectSettings, known: bool) -> Result<Outcome> {
    match store.project(&project.repo)? {
        Some(stored) if same_project(store, project, &stored)? => Ok(Outcome::Kept),
        Some(_) => Ok(Outcome::Differs),
        None if known => Ok(Outcome::Kept),
        None => {
            store.save_project(&without_unused_reviewer(store, project)?)?;
            Ok(Outcome::Stored)
        }
    }
}

/// A file could name a reviewer that is gone as long as the project did not
/// review with it.
pub(super) fn without_unused_reviewer(
    store: &Store,
    project: &ProjectSettings,
) -> Result<ProjectSettings> {
    let mut project = project.clone();
    if project.review.self_review != SelfReview::OtherAgent
        && let Some(key) = project.review.reviewer_agent.as_deref()
        && store.runtime_of(key)?.is_none()
    {
        project.review.reviewer_agent = None;
    }
    Ok(project)
}

fn adopt_policy(
    store: &Store,
    declared: &Declared,
    seen: &mut Adopted,
    said: &mut Said,
) -> Result<()> {
    let before = store.policy()?;
    let mut stored = before.clone();
    for (key, path) in Policy::KEYS {
        let Some(value) = declared.policy.get(key)? else {
            continue;
        };
        let outcome = match stored.get(key)? {
            Some(same) if same == value => Outcome::Kept,
            Some(_) => Outcome::Differs,
            None if seen.policy.contains(key) => Outcome::Kept,
            None => {
                stored.set(key, value)?;
                Outcome::Stored
            }
        };
        said.push((path.to_owned(), Ok(outcome)));
        seen.policy.insert(key.to_owned());
    }
    if stored != before {
        store.save_policy(&stored)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
