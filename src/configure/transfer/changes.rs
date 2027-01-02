//! Applying only what changed in the documents since they were last applied
//! this way, so that what a person set on the web page meanwhile stays.
//!
//! An image that brings its settings applies them at every start. The store
//! keeps what its files said the last time: a setting that they still say the
//! same of is left as it is stored, and one that they say differently now is
//! taken from them.

use super::{Applied, Document, ProfileEntry, RuntimeEntry, run};
use crate::{
    db::Store,
    lifecycle::Services,
    settings::{Policy, ProjectSettings},
};
use anyhow::Result;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, path::Path};

/// What the documents said, by entry (`runtime claude`, `project me/app`).
pub type Said = BTreeMap<String, Value>;

/// Like [`apply`](super::apply), for what the documents say differently since
/// the last time. An entry they did not name then is applied in full, and one
/// deleted since stays deleted while they say the same of it. When the mix of
/// stored and new settings does not hold, the documents win in full: the daemon
/// starts only after this, so nobody could mend the mix on the web page.
pub fn apply_changes(svc: &Services, documents: &[Document], dry_run: bool) -> Result<Applied> {
    let mut now = Said::new();
    for document in documents {
        document.say(&mut now)?;
    }
    let before = svc.store.applied_settings()?;
    let changed = documents
        .iter()
        .map(|d| d.changed_since(&before, svc))
        .collect::<Result<Vec<_>>>();
    let error = match changed.and_then(|changed| run(svc, &changed, dry_run, Some(&now))) {
        Ok(applied) => return Ok(applied),
        Err(e) => e,
    };
    let mut applied = run(svc, documents, dry_run, Some(&now))?;
    applied.warnings.push(format!(
        "the files were applied in full, over changes made on the web page, \
         which do not work with what changed in the files: {error:#}"
    ));
    Ok(applied)
}

fn runtime_key(name: &str) -> String {
    format!("runtime {name}")
}

fn profile_key(id: &str) -> String {
    format!("profile {id}")
}

fn project_key(repo: &str) -> String {
    format!("project {}", repo.to_lowercase())
}

/// The policy has an entry per key, as a document may name only some.
fn policy_key(key: &str) -> String {
    format!("policy {key}")
}

impl Document {
    /// Add what this document says to `said`.
    fn say(&self, said: &mut Said) -> Result<()> {
        for (name, entry) in &self.runtimes {
            said.insert(runtime_key(name), entry.to_json()?);
        }
        for (id, entry) in &self.profiles {
            said.insert(profile_key(id), serde_json::to_value(entry)?);
        }
        for project in &self.projects {
            said.insert(project_key(&project.repo), serde_json::to_value(project)?);
        }
        for (key, value) in policy_fields(&self.policy)? {
            said.insert(policy_key(&key), value);
        }
        Ok(())
    }

    /// This document with the stored value of each setting that it says the
    /// same of as `before`.
    fn changed_since(&self, before: &Said, svc: &Services) -> Result<Self> {
        let store = &svc.store;
        let policy = policy_fields(&self.policy)?
            .into_iter()
            .filter(|(key, value)| before.get(&policy_key(key)) != Some(value));
        Ok(Self {
            runtimes: self.changed_runtimes(before, store)?,
            profiles: self.changed_profiles(before, store)?,
            projects: self.changed_projects(before, store)?,
            policy: serde_json::from_value(Value::Object(policy.collect()))?,
        })
    }

    fn changed_runtimes(
        &self,
        before: &Said,
        store: &Store,
    ) -> Result<BTreeMap<String, RuntimeEntry>> {
        let stored = store.runtimes()?;
        let mut changed = BTreeMap::new();
        for (name, entry) in &self.runtimes {
            let stored = stored.get(name).map(|r| RuntimeEntry::stored(store, r));
            let stored = stored.transpose()?.map(|r| r.to_json()).transpose()?;
            let said = before.get(&runtime_key(name));
            if let Some(value) = kept(said, entry.to_json()?, stored.as_ref()) {
                let entry = RuntimeEntry::parse(serde_yaml::to_value(value)?, Path::new(""))?;
                changed.insert(name.clone(), entry);
            }
        }
        Ok(changed)
    }

    fn changed_profiles(
        &self,
        before: &Said,
        store: &Store,
    ) -> Result<BTreeMap<String, ProfileEntry>> {
        let mut changed = BTreeMap::new();
        for (id, entry) in &self.profiles {
            let stored = store.profile(id)?.as_ref().map(ProfileEntry::of);
            let stored = stored.map(serde_json::to_value).transpose()?;
            let said = before.get(&profile_key(id));
            if let Some(value) = kept(said, serde_json::to_value(entry)?, stored.as_ref()) {
                changed.insert(id.clone(), serde_json::from_value(value)?);
            }
        }
        Ok(changed)
    }

    fn changed_projects(&self, before: &Said, store: &Store) -> Result<Vec<ProjectSettings>> {
        let mut changed = Vec::new();
        for project in &self.projects {
            let stored = store.project(&project.repo)?;
            let stored = stored.map(serde_json::to_value).transpose()?;
            let said = before.get(&project_key(&project.repo));
            if let Some(value) = kept(said, serde_json::to_value(project)?, stored.as_ref()) {
                changed.push(serde_json::from_value(value)?);
            }
        }
        Ok(changed)
    }
}

fn policy_fields(policy: &Policy) -> Result<Map<String, Value>> {
    Ok(serde_json::from_value(serde_json::to_value(policy)?)?)
}

/// One entry to apply, or `None` for one that was deleted and did not change.
fn kept(before: Option<&Value>, now: Value, stored: Option<&Value>) -> Option<Value> {
    match before {
        None => Some(now),
        Some(_) => merge(before, Some(&now), stored),
    }
}

/// `stored` where the document says the same as `before`, else `now`, setting
/// by setting.
fn merge(before: Option<&Value>, now: Option<&Value>, stored: Option<&Value>) -> Option<Value> {
    if before == now {
        return stored.cloned();
    }
    let (Some(Value::Object(before)), Some(Value::Object(now)), Some(Value::Object(stored))) =
        (before, now, stored)
    else {
        return now.cloned();
    };
    let keys = before.keys().chain(now.keys()).chain(stored.keys());
    let value = |key: &String| {
        let (before, now, stored) = (before.get(key), now.get(key), stored.get(key));
        // A text with the id of another resource would overwrite that one.
        if key == "instructions" && before != now {
            return now.cloned();
        }
        merge(before, now, stored)
    };
    let merged = keys.filter_map(|key| Some((key.clone(), value(key)?)));
    Some(Value::Object(merged.collect()))
}

#[cfg(test)]
mod tests;
