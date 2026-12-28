//! Installed plugins and their versions: see `crate::plugins`.

use super::{
    Store,
    agents::{found, json},
    now,
};
use crate::{
    agents::InUse,
    plugins::{Approval, Plugin, PluginVersion},
};
use amaru_plugin::manifest::{Manifest, digest};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};

/// The workflows that run a plugin (`?1`), or one version of it (`?2`): the
/// newest published version of a workflow, or an older one a run still uses.
const USERS: &str = "SELECT DISTINCT w.name FROM workflow_versions v
  JOIN workflows w ON w.id = v.workflow_id, json_each(v.graph, '$.nodes') n
 WHERE json_extract(n.value, '$.kind') = 'plugin'
   AND json_extract(n.value, '$.plugin') = ?1
   AND (?2 IS NULL OR json_extract(n.value, '$.version') = ?2)
   AND ((w.archived = 0 AND v.version = (SELECT MAX(p.version) FROM workflow_versions p
           WHERE p.workflow_id = w.id AND p.published_at IS NOT NULL))
     OR EXISTS (SELECT 1 FROM workflow_runs r WHERE r.workflow_id = v.workflow_id
           AND r.version = v.version AND r.status IN ('running', 'suspended')))
 ORDER BY w.name";

type VersionRow = (String, String, String, u64, String, Option<String>, String);

fn version(row: VersionRow) -> Result<PluginVersion> {
    let (version, digest, source, size, manifest, approval, created_at) = row;
    let corrupt = || format!("corrupt plugin version {version}");
    let manifest = serde_json::from_str(&manifest).with_context(corrupt)?;
    let approval = approval
        .map(|a| serde_json::from_str(&a))
        .transpose()
        .with_context(corrupt)?;
    Ok(PluginVersion {
        version,
        digest,
        source,
        size,
        manifest,
        approval,
        created_at,
    })
}

/// The versions of a plugin, the newest first.
fn versions(c: &Connection, id: &str) -> Result<Vec<PluginVersion>> {
    let mut stmt = c.prepare(
        "SELECT version, digest, source, length(file), manifest, approval, created_at
         FROM plugin_versions WHERE plugin_id = ?1 ORDER BY rowid DESC",
    )?;
    let row = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
        ))
    };
    let rows = stmt
        .query_map([id], row)?
        .collect::<rusqlite::Result<Vec<VersionRow>>>()?;
    rows.into_iter().map(version).collect()
}

fn plugin(c: &Connection, id: &str) -> Result<Option<Plugin>> {
    let sql = "SELECT enabled, created_at, updated_at FROM plugins WHERE id = ?1";
    let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    let Some((enabled, created_at, updated_at)) = c.query_row(sql, [id], row).optional()? else {
        return Ok(None);
    };
    Ok(Some(Plugin {
        id: id.to_owned(),
        enabled,
        versions: versions(c, id)?,
        created_at,
        updated_at,
    }))
}

fn users(c: &Connection, id: &str, version: Option<&str>) -> Result<Vec<String>> {
    let mut stmt = c.prepare(USERS)?;
    let rows = stmt.query_map(params![id, version], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn refuse_used(c: &Connection, id: &str, version: Option<&str>) -> Result<()> {
    let users = users(c, id, version)?;
    if !users.is_empty() {
        bail!(InUse(format!(
            "in use by the workflow {}",
            users.join(", ")
        )));
    }
    Ok(())
}

fn touch(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE plugins SET updated_at = ?2 WHERE id = ?1",
        params![id, now()],
    )?;
    Ok(())
}

/// What a new version may use at once: nothing to approve when it asks for
/// nothing, else what a person approved for the newest version from the same
/// source that asks for the same.
fn inherited(manifest: &Manifest, before: &[PluginVersion], source: &str) -> Option<Approval> {
    if manifest.hosts.is_empty() && manifest.secrets.is_empty() {
        return Some(Approval::default());
    }
    let same = before
        .iter()
        .filter(|v| v.source.eq_ignore_ascii_case(source))
        .find(|v| v.approval.is_some() && v.manifest.asks_the_same(manifest))?;
    let approval = same.approval.clone()?;
    // A secret that it needs may have been optional.
    approval.clean(manifest).ok()
}

fn insert_version(c: &Connection, manifest: &Manifest, file: &[u8], source: &str) -> Result<()> {
    let id = &manifest.id;
    let approval = inherited(manifest, &versions(c, id)?, source);
    let approval = approval.as_ref().map(json).transpose()?;
    c.execute(
        "INSERT INTO plugin_versions
           (plugin_id, version, digest, manifest, approval, file, created_at, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            manifest.version,
            digest(file),
            json(manifest)?,
            approval,
            file,
            now(),
            source
        ],
    )?;
    Ok(())
}

impl Store {
    /// The installed plugins by id.
    pub fn plugins(&self) -> Result<Vec<Plugin>> {
        self.with(|c| {
            let ids = super::agents::ids(c, "SELECT id FROM plugins ORDER BY id")?;
            let all = ids.iter().map(|id| plugin(c, id));
            Ok(all
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect())
        })
    }

    pub fn plugin(&self, id: &str) -> Result<Option<Plugin>> {
        self.with(|c| plugin(c, id))
    }

    /// The file of the version with this digest, checked against it.
    pub fn plugin_file(&self, id: &str, of: &str) -> Result<Vec<u8>> {
        let sql = "SELECT file FROM plugin_versions WHERE plugin_id = ?1 AND digest = ?2";
        let file: Vec<u8> = self
            .with(|c| Ok(c.query_row(sql, [id, of], |r| r.get(0)).optional()?))?
            .with_context(|| format!("the plugin {id} has no file {of}"))?;
        if digest(&file) != of {
            bail!("the file of the plugin {id} changed since it was installed");
        }
        Ok(file)
    }

    /// Install a plugin, or another version of it. The same file again changes
    /// nothing; another file for a version that is there is refused. `source` is
    /// the marketplace it is from, or empty.
    pub fn add_plugin(&self, manifest: &Manifest, file: &[u8], source: &str) -> Result<Plugin> {
        let id = &manifest.id;
        self.write(|c| {
            let there = versions(c, id)?;
            if let Some(v) = there.iter().find(|v| v.version == manifest.version) {
                if v.digest != digest(file) {
                    bail!(InUse(format!(
                        "another file is installed as {id} {}: give the new one its own version",
                        manifest.version
                    )));
                }
                return Ok(());
            }
            c.execute(
                "INSERT INTO plugins (id, enabled, created_at, updated_at) VALUES (?1, 1, ?2, ?2)
                 ON CONFLICT (id) DO UPDATE SET updated_at = ?2",
                params![id, now()],
            )?;
            insert_version(c, manifest, file, source)
        })?;
        self.plugin(id)?.context("the plugin was not saved")
    }

    /// Let a version use what `approval` says.
    pub fn approve_plugin(&self, id: &str, version: &str, approval: &Approval) -> Result<()> {
        self.write(|c| {
            let changed = c.execute(
                "UPDATE plugin_versions SET approval = ?3 WHERE plugin_id = ?1 AND version = ?2",
                params![id, version, json(approval)?],
            )?;
            found(changed, "plugin version", version)?;
            touch(c, id)
        })
    }

    /// Turn a plugin on or off.
    pub fn enable_plugin(&self, id: &str, enabled: bool) -> Result<()> {
        self.write(|c| {
            let changed = c.execute(
                "UPDATE plugins SET enabled = ?2 WHERE id = ?1",
                params![id, enabled],
            )?;
            found(changed, "plugin", id)?;
            touch(c, id)
        })
    }

    /// The names of the workflows that run the plugin, or one version of it.
    pub fn plugin_users(&self, id: &str, version: Option<&str>) -> Result<Vec<String>> {
        self.with(|c| users(c, id, version))
    }

    /// Remove a version that no workflow runs; with the last one goes the plugin.
    pub fn remove_plugin_version(&self, id: &str, version: &str) -> Result<()> {
        self.write(|c| {
            refuse_used(c, id, Some(version))?;
            let changed = c.execute(
                "DELETE FROM plugin_versions WHERE plugin_id = ?1 AND version = ?2",
                [id, version],
            )?;
            found(changed, "plugin version", version)?;
            c.execute(
                "DELETE FROM plugins WHERE id = ?1
                 AND NOT EXISTS (SELECT 1 FROM plugin_versions WHERE plugin_id = ?1)",
                [id],
            )?;
            touch(c, id)
        })
    }

    /// Remove a plugin that no workflow runs, with all its versions.
    pub fn remove_plugin(&self, id: &str) -> Result<()> {
        self.write(|c| {
            refuse_used(c, id, None)?;
            c.execute("DELETE FROM plugin_versions WHERE plugin_id = ?1", [id])?;
            let changed = c.execute("DELETE FROM plugins WHERE id = ?1", [id])?;
            found(changed, "plugin", id)
        })
    }
}

#[cfg(test)]
mod tests;
