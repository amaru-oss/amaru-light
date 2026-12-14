//! The MCP servers a turn's agent gets: those its profile uses on this
//! project, enabled, with every secret they name set.
//!
//! A turn takes the servers as they are when it starts, so a server added,
//! changed or disabled on the page counts from the next turn on, also in a
//! ticket already running.

use super::Job;
use crate::{
    agent::Agent,
    mcp::{McpLaunch, active_servers},
    process,
};
use anyhow::Result;
use serde_json::json;

impl Job<'_> {
    /// The servers for a turn of `agent`; `None` when it is not a profile,
    /// and the CLI keeps whatever its own configuration has. A server that
    /// cannot start is left out, with an `MCP_SERVER_FAILED` event that says
    /// why; the turn goes on without it.
    pub(super) fn mcp_servers(
        &self,
        agent_name: &str,
        agent: &Agent,
        session: Option<&str>,
    ) -> Result<Option<Vec<McpLaunch>>> {
        let resolved = self.resolved(agent_name, session)?;
        let (Some(profile), Some(role)) = (&resolved.profile, &resolved.role) else {
            return Ok(None);
        };
        let ids = active_servers(&role.mcp_servers, &profile.mcp_servers, &self.project.repo);
        let mut launches = Vec::new();
        for id in ids {
            launches.extend(self.usable_server(id)?);
        }
        for (key, why) in agent.mcp(&launches).skipped {
            self.mcp_failed(&key, &why);
            launches.retain(|l| l.key != key);
        }
        if !launches.is_empty() {
            let keys: Vec<&str> = launches.iter().map(|l| l.key.as_str()).collect();
            self.note_event(
                "MCP_SERVERS",
                &json!({ "agent": agent_name, "servers": keys }),
            );
        }
        Ok(Some(launches))
    }

    /// The server `id` as a turn starts it; `None` when it is gone,
    /// disabled, or names a secret that is not set (an event says so).
    fn usable_server(&self, id: String) -> Result<Option<McpLaunch>> {
        let Some(server) = self.svc.store.mcp_server(&id)? else {
            return Ok(None);
        };
        if !server.spec.enabled {
            return Ok(None);
        }
        let missing = server.spec.missing(&|n| process::env_var(n).is_some());
        if let Some(name) = missing.first() {
            self.mcp_failed(&id, &format!("the secret {name} is not set"));
            return Ok(None);
        }
        Ok(Some(McpLaunch {
            key: id,
            spec: server.spec,
        }))
    }

    fn mcp_failed(&self, server: &str, reason: &str) {
        self.log(&format!("MCP server {server} left out: {reason}"));
        self.note_event(
            "MCP_SERVER_FAILED",
            &json!({ "server": server, "reason": reason }),
        );
    }
}
