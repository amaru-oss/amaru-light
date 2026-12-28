//! Plugins: WebAssembly files that do a step of a workflow.
//!
//! A plugin is installed for the whole daemon, in one or more versions. A
//! version never changes: its file is kept with its digest, and a workflow
//! names both. Before it runs, a person approves the addresses it may call and
//! says which secret each of its secrets is ([`Approval`]).
//!
//! The daemon trusts a plugin with nothing. It runs in a process of its own
//! ([`host`]), and every request it asks for is checked and sent by the daemon
//! ([`gate`]), which puts the secrets in: the plugin never sees one.

pub mod gate;
pub mod host;
pub mod market;

use crate::workflow::model::{Field, PluginStep};
use amaru_plugin::manifest::{Manifest, is_address};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// An installed plugin, with its versions from the newest.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Plugin {
    pub id: String,
    /// Off: its steps stop until a person turns it on again.
    pub enabled: bool,
    pub versions: Vec<PluginVersion>,
    pub created_at: String,
    pub updated_at: String,
}

/// One version of a plugin, without its file.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct PluginVersion {
    pub version: String,
    pub digest: String,
    /// The marketplace it came from; empty when a person gave the file.
    pub source: String,
    /// The size of its file in bytes.
    pub size: u64,
    pub manifest: Manifest,
    /// None until a person approved what it asks for.
    pub approval: Option<Approval>,
    pub created_at: String,
}

/// What a person lets a version of a plugin use.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Approval {
    /// The address of each host in the manifest, as `https://example.com`.
    pub hosts: BTreeMap<String, String>,
    /// The name of Amaru's secret for each secret in the manifest. An optional
    /// one may be left out.
    pub secrets: BTreeMap<String, String>,
}

impl Approval {
    /// Fail when `manifest` needs more.
    fn covers(&self, manifest: &Manifest) -> Result<()> {
        let approved = |name: &String| self.hosts.contains_key(name);
        if let Some(h) = manifest.hosts.iter().find(|h| !approved(&h.name)) {
            bail!("approve an address for {}", h.name);
        }
        let given = |name: &String| self.secrets.contains_key(name);
        if let Some(s) = manifest
            .secrets
            .iter()
            .find(|s| s.required && !given(&s.name))
        {
            bail!("choose the secret for {}", s.name);
        }
        Ok(())
    }

    /// The approval, when it covers all that `manifest` needs and nothing else.
    pub fn clean(mut self, manifest: &Manifest) -> Result<Self> {
        self.secrets.retain(|_, secret| !secret.trim().is_empty());
        for (name, address) in &mut self.hosts {
            *address = address.trim().trim_end_matches('/').to_ascii_lowercase();
            if manifest.host(name).is_none() {
                bail!("the plugin has no host {name}");
            }
            if !is_address(address) {
                bail!("the address of {name} must be like https://example.com");
            }
        }
        for (name, secret) in &mut self.secrets {
            *secret = secret.trim().to_owned();
            if !manifest.secrets.iter().any(|s| s.name == *name) {
                bail!("the plugin has no secret {name}");
            }
        }
        self.covers(manifest)?;
        Ok(self)
    }
}

impl PluginVersion {
    /// Amaru's secrets that this version needs and that have no value.
    pub fn missing_secrets(&self, is_set: &dyn Fn(&str) -> bool) -> Vec<String> {
        let approved = self.approval.iter().flat_map(|a| a.secrets.values());
        approved.filter(|name| !is_set(name)).cloned().collect()
    }

    /// Why this version cannot run, if it cannot.
    fn stopped(&self, name: &str, is_set: &dyn Fn(&str) -> bool) -> Option<String> {
        if self.approval.is_none() {
            return Some(format!(
                "Nobody approved yet what version {} of the plugin {name} may use.",
                self.version
            ));
        }
        let missing = self.missing_secrets(is_set);
        (!missing.is_empty())
            .then(|| format!("The plugin {name} needs the secret {}.", missing.join(", ")))
    }
}

/// The version a step names, or why it cannot run it.
pub fn usable<'a>(
    plugin: Option<&'a Plugin>,
    step: &PluginStep,
    is_set: &dyn Fn(&str) -> bool,
) -> Result<&'a PluginVersion, String> {
    let named = format!("{} {}", step.plugin, step.version);
    let Some(plugin) = plugin else {
        return Err(format!("The plugin {} is not installed.", step.plugin));
    };
    let Some(version) = plugin.versions.iter().find(|v| v.version == step.version) else {
        return Err(format!("The plugin {named} is not installed."));
    };
    if version.digest != step.digest {
        return Err(format!(
            "The installed plugin {named} is not the file this workflow was made with."
        ));
    }
    if !plugin.enabled {
        return Err(format!("The plugin {} is turned off.", step.plugin));
    }
    match version.stopped(&step.plugin, is_set) {
        Some(why) => Err(why),
        None => Ok(version),
    }
}

/// What is wrong with how a step uses `version`: its settings, and the outputs
/// it says the plugin has.
pub fn misused(version: &PluginVersion, step: &PluginStep) -> Vec<String> {
    let manifest = &version.manifest;
    let mut out = Vec::new();
    for name in step.config.keys() {
        if !manifest.config.iter().any(|f| f.name == *name) {
            out.push(format!("The plugin has no setting {name}."));
        }
    }
    for field in &manifest.config {
        let value = step.config.get(&field.name).filter(|v| !v.is_empty());
        out.extend(match value {
            None if field.required => Some(format!("The setting {} has no value.", field.name)),
            // Its value is known only when the step runs.
            Some(v) if !crate::workflow::validate::placeholders_in(v).is_empty() => None,
            Some(v) => Manifest::misfit(field, v),
            None => None,
        });
    }
    if step.outputs != manifest.outputs {
        out.push("The outputs of the step are not the ones of the plugin.".to_owned());
    }
    out
}

/// A setting as the plugin gets it: as the type it has, not as text.
pub fn typed(field: &Field, value: &str) -> Result<serde_json::Value, String> {
    use crate::workflow::model::FieldType;
    if let Some(why) = Manifest::misfit(field, value) {
        return Err(why);
    }
    Ok(match field.kind {
        FieldType::Text | FieldType::Choice => value.into(),
        FieldType::Number | FieldType::Boolean => serde_json::from_str(value.trim())
            .map_err(|_| format!("{} is no value.", field.name))?,
    })
}

#[cfg(test)]
mod tests;
