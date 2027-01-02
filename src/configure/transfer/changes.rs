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
use serde_json::{Map, Value, json};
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
        .map(|d| d.changed_since(&before, &now, &svc.store))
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
            said.insert(project_key(&project.repo), project_json(project)?);
        }
        for (key, value) in policy_fields(&self.policy)? {
            said.insert(policy_key(&key), value);
        }
        Ok(())
    }

    /// This document with the stored value of each setting that it says the
    /// same of as `before`. What a later document says otherwise (`now` holds
    /// what the last one says) is left to that one.
    fn changed_since(&self, before: &Said, now: &Said, store: &Store) -> Result<Self> {
        let policy = policy_fields(&self.policy)?
            .into_iter()
            .filter(|(key, value)| {
                let key = policy_key(key);
                now.get(&key) == Some(value) && before.get(&key) != Some(value)
            });
        Ok(Self {
            runtimes: self.changed_runtimes(before, now, store)?,
            profiles: self.changed_profiles(before, now, store)?,
            projects: self.changed_projects(before, now, store)?,
            policy: serde_json::from_value(Value::Object(policy.collect()))?,
        })
    }

    fn changed_runtimes(
        &self,
        before: &Said,
        now: &Said,
        store: &Store,
    ) -> Result<BTreeMap<String, RuntimeEntry>> {
        let stored = store.runtimes()?;
        let mut changed = BTreeMap::new();
        for (name, entry) in &self.runtimes {
            let key = runtime_key(name);
            let value = entry.to_json()?;
            if now.get(&key) != Some(&value) {
                continue;
            }
            let stored = stored.get(name).map(|r| RuntimeEntry::stored(store, r));
            let mut stored = stored.transpose()?.map(|r| r.to_json()).transpose()?;
            let mut said = before.get(&key).cloned();
            if said
                .as_ref()
                .is_some_and(|said| said["driver"] != value["driver"])
            {
                let both = [said.as_mut(), stored.as_mut()];
                both.into_iter().flatten().for_each(forget_cli);
            }
            if let Some(value) = kept(said.as_ref(), value, stored.as_ref()) {
                let mut kept = RuntimeEntry::parse(serde_yaml::to_value(value)?, Path::new(""))?;
                // Still without a value: say so at every start.
                let unset = entry.withheld.iter();
                let unset = unset.filter(|name| !kept.settings.env.contains_key(*name));
                kept.withheld.extend(unset.cloned().collect::<Vec<_>>());
                changed.insert(name.clone(), kept);
            }
        }
        Ok(changed)
    }

    fn changed_profiles(
        &self,
        before: &Said,
        now: &Said,
        store: &Store,
    ) -> Result<BTreeMap<String, ProfileEntry>> {
        let mut changed = BTreeMap::new();
        for (id, entry) in &self.profiles {
            let key = profile_key(id);
            let value = serde_json::to_value(entry)?;
            if now.get(&key) != Some(&value) {
                continue;
            }
            let stored = store.profile(id)?.as_ref().map(ProfileEntry::of);
            let stored = stored.map(serde_json::to_value).transpose()?;
            if let Some(value) = kept(before.get(&key), value, stored.as_ref()) {
                changed.insert(id.clone(), serde_json::from_value(value)?);
            }
        }
        Ok(changed)
    }

    fn changed_projects(
        &self,
        before: &Said,
        now: &Said,
        store: &Store,
    ) -> Result<Vec<ProjectSettings>> {
        let mut changed = Vec::new();
        for project in &self.projects {
            let key = project_key(&project.repo);
            let value = project_json(project)?;
            if now.get(&key) != Some(&value) {
                continue;
            }
            let stored = store.project(&project.repo)?;
            let stored = stored.as_ref().map(project_json).transpose()?;
            if let Some(value) = kept(before.get(&key), value, stored.as_ref()) {
                changed.push(serde_json::from_value(value)?);
            }
        }
        Ok(changed)
    }
}

/// A project with the sections it leaves out at their defaults, so that they
/// are compared setting by setting too.
fn project_json(project: &ProjectSettings) -> Result<Value> {
    let mut value = serde_json::to_value(project)?;
    let agents = &project.effort.agents;
    value["effort"] = serde_json::to_value(&project.effort)?;
    value["effort"]["agents"] = json!({
        "plan": agents.plan,
        "implement": agents.implement,
        "review": agents.review,
    });
    value["pr_review"] = serde_json::to_value(&project.pr_review)?;
    value["attribution"] = serde_json::to_value(&project.attribution)?;
    value["backport"] = serde_json::to_value(&project.backport)?;
    Ok(value)
}

/// Keep of a runtime only what another CLI can use, as a change on the web
/// page does.
fn forget_cli(runtime: &mut Value) {
    if let Value::Object(fields) = runtime {
        fields.retain(|key, _| matches!(&**key, "env" | "setup" | "endpoint" | "instructions"));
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
