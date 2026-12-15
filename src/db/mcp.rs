//! MCP servers and their links to roles and profiles: see `crate::mcp`.

use super::{
    Store,
    agents::{Table, exists, found, json, names, unique_id},
    now,
};
use crate::{
    agents::{InUse, Role, slug},
    mcp::{McpServer, McpServerSpec, McpTest, ProfileMcpServer},
};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, Row, params};

const SERVER: &str = "SELECT id, catalog, data, last_test, created_at, updated_at FROM mcp_servers";

fn server_row(r: &Row<'_>) -> rusqlite::Result<[Option<String>; 6]> {
    Ok([
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
    ])
}

fn server(
    [id, catalog, data, last_test, created_at, updated_at]: [Option<String>; 6],
) -> Result<McpServer> {
    let id = id.unwrap_or_default();
    let spec = serde_json::from_str(data.as_deref().unwrap_or_default())
        .with_context(|| format!("corrupt MCP server {id}"))?;
    let last_test = last_test
        .as_deref()
        .map(serde_json::from_str::<McpTest>)
        .transpose()
        .with_context(|| format!("corrupt test of MCP server {id}"))?;
    Ok(McpServer {
        id,
        catalog,
        spec,
        last_test,
        created_at: created_at.unwrap_or_default(),
        updated_at: updated_at.unwrap_or_default(),
    })
}

impl Store {
    pub fn mcp_servers(&self) -> Result<Vec<McpServer>> {
        let rows = self.with(|c| {
            let mut stmt = c.prepare(&format!("{SERVER} ORDER BY name COLLATE NOCASE"))?;
            let rows = stmt.query_map([], server_row)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        rows.into_iter().map(server).collect()
    }

    pub fn mcp_server(&self, id: &str) -> Result<Option<McpServer>> {
        let row = self.with(|c| {
            Ok(
                c.query_row(&format!("{SERVER} WHERE id = ?1"), [id], server_row)
                    .optional()?,
            )
        })?;
        row.map(server).transpose()
    }

    /// Add a server; `catalog` names the catalog entry it comes from, and
    /// `roles` the roles that make it available, all in one transaction.
    pub fn create_mcp_server(
        &self,
        spec: &McpServerSpec,
        catalog: Option<&str>,
        roles: &[String],
    ) -> Result<McpServer> {
        let id = self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let id = unique_id(&tx, Table::McpServers, &slug(&spec.name))?;
            tx.execute(
                "INSERT INTO mcp_servers (id, name, catalog, data, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                params![id, spec.name, catalog, json(spec)?, now()],
            )?;
            link_roles(&tx, &id, roles)?;
            tx.commit()?;
            Ok(id)
        })?;
        self.mcp_server(&id)?
            .context("the MCP server was not saved")
    }

    pub fn update_mcp_server(&self, id: &str, spec: &McpServerSpec) -> Result<McpServer> {
        self.with(|c| {
            let changed = c.execute(
                "UPDATE mcp_servers SET name = ?2, data = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, spec.name, json(spec)?, now()],
            )?;
            found(changed, "MCP server", id)
        })?;
        self.mcp_server(id)?.context("the MCP server was not saved")
    }

    /// Remember the last test; it does not change `updated_at`.
    pub fn record_mcp_test(&self, id: &str, test: &McpTest) -> Result<()> {
        self.with(|c| {
            let changed = c.execute(
                "UPDATE mcp_servers SET last_test = ?2 WHERE id = ?1",
                params![id, json(test)?],
            )?;
            found(changed, "MCP server", id)
        })
    }

    /// The roles and profiles that use a server, as `role X`, `profile Y`.
    pub fn mcp_server_users(&self, id: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut users = names(
                c,
                "SELECT 'role ' || r.name FROM role_mcp_servers x JOIN roles r ON r.id = x.role_id
                 WHERE x.server_id = ?1 ORDER BY r.name",
                id,
            )?;
            users.extend(names(
                c,
                "SELECT DISTINCT 'profile ' || p.name FROM profile_mcp_servers x
                 JOIN profiles p ON p.id = x.profile_id WHERE x.server_id = ?1 ORDER BY p.name",
                id,
            )?);
            Ok(users)
        })
    }

    /// The ids of the roles that make a server available.
    pub fn mcp_server_roles(&self, id: &str) -> Result<Vec<String>> {
        self.with(|c| {
            names(
                c,
                "SELECT role_id FROM role_mcp_servers WHERE server_id = ?1 ORDER BY role_id",
                id,
            )
        })
    }

    /// Make the server available to exactly `roles`.
    pub fn set_mcp_server_roles(&self, id: &str, roles: &[String]) -> Result<Vec<String>> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            exists(&tx, Table::McpServers, id)?;
            tx.execute("DELETE FROM role_mcp_servers WHERE server_id = ?1", [id])?;
            link_roles(&tx, id, roles)?;
            Ok(tx.commit()?)
        })?;
        self.mcp_server_roles(id)
    }

    /// Make exactly `servers` available to the role.
    pub fn set_role_mcp_servers(&self, role: &str, servers: &[String]) -> Result<Role> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            exists(&tx, Table::Roles, role)?;
            tx.execute("DELETE FROM role_mcp_servers WHERE role_id = ?1", [role])?;
            for s in servers {
                exists(&tx, Table::McpServers, s)?;
                tx.execute(
                    "INSERT OR IGNORE INTO role_mcp_servers (role_id, server_id) VALUES (?1, ?2)",
                    params![role, s],
                )?;
            }
            tx.execute(
                "UPDATE roles SET updated_at = ?2 WHERE id = ?1",
                params![role, now()],
            )?;
            Ok(tx.commit()?)
        })?;
        self.role(role)?.context("the role was not saved")
    }

    /// Delete a server that no role or profile uses.
    pub fn delete_mcp_server(&self, id: &str) -> Result<()> {
        self.mcp_server(id)?
            .with_context(|| format!("no MCP server {id}"))?;
        let users = self.mcp_server_users(id)?;
        if !users.is_empty() {
            bail!(InUse(format!("in use by {}", users.join(", "))));
        }
        self.with(|c| {
            c.execute("DELETE FROM mcp_servers WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}

fn link_roles(c: &Connection, server: &str, roles: &[String]) -> Result<()> {
    for role in roles {
        exists(c, Table::Roles, role)?;
        c.execute(
            "INSERT OR IGNORE INTO role_mcp_servers (role_id, server_id) VALUES (?1, ?2)",
            params![role, server],
        )?;
    }
    Ok(())
}

pub(super) fn role_servers(c: &Connection, id: &str) -> Result<Vec<String>> {
    names(
        c,
        "SELECT server_id FROM role_mcp_servers WHERE role_id = ?1 ORDER BY server_id",
        id,
    )
}

pub(super) fn profile_servers(c: &Connection, id: &str) -> Result<Vec<ProfileMcpServer>> {
    let mut stmt = c.prepare(
        "SELECT server_id, project, active FROM profile_mcp_servers
         WHERE profile_id = ?1 ORDER BY server_id, project",
    )?;
    let rows = stmt.query_map([id], |r| {
        let project: String = r.get(1)?;
        Ok(ProfileMcpServer {
            server: r.get(0)?,
            project: (!project.is_empty()).then_some(project),
            active: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn save_profile_servers(
    c: &Connection,
    id: &str,
    servers: &[ProfileMcpServer],
) -> Result<()> {
    c.execute(
        "DELETE FROM profile_mcp_servers WHERE profile_id = ?1",
        [id],
    )?;
    for s in servers {
        exists(c, Table::McpServers, &s.server)?;
        c.execute(
            "INSERT OR REPLACE INTO profile_mcp_servers (profile_id, server_id, project, active)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, s.server, s.project.as_deref().unwrap_or(""), s.active],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
