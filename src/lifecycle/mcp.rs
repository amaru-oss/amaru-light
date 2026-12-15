//! The MCP servers a turn's agent gets: those its profile uses on this
//! project, enabled, with every secret they name set.
//!
//! A turn takes the servers as they are when it starts, so a server added,
//! changed or disabled on the page counts from the next turn on, also in a
//! ticket already running. Cron agent jobs get their profile's servers the
//! same way.

use super::{Job, Resolved, Services};
use crate::{
    agent::Agent,
    mcp::{McpLaunch, active_servers},
    process,
};
use anyhow::Result;
use serde_json::json;

/// The servers a profile's turn starts, and why each other one it names is
/// left out.
#[derive(Debug, Default)]
pub struct McpChoice {
    pub launches: Vec<McpLaunch>,
    /// `(server, reason)`: gone servers and disabled ones are not listed.
    pub left_out: Vec<(String, String)>,
}

impl Services {
    /// The servers for a turn of `resolved` on `repo`; `None` when it is not
    /// a profile, and the CLI keeps whatever its own configuration has. A
    /// server that names a secret that is not set, or that `agent`'s driver
    /// cannot start, is left out; the turn goes on without it.
    pub fn mcp_choice(
        &self,
        resolved: &Resolved,
        agent: &Agent,
        repo: &str,
    ) -> Result<Option<McpChoice>> {
        let (Some(profile), Some(role)) = (&resolved.profile, &resolved.role) else {
            return Ok(None);
        };
        let mut choice = McpChoice::default();
        for id in active_servers(&role.mcp_servers, &profile.mcp_servers, repo) {
            let Some(server) = self.store.mcp_server(&id)? else {
                continue;
            };
            if !server.spec.enabled {
                continue;
            }
            let missing = server.spec.missing(&|n| process::env_var(n).is_some());
            if let Some(name) = missing.first() {
                choice
                    .left_out
                    .push((id, format!("the secret {name} is not set")));
                continue;
            }
            choice.launches.push(McpLaunch {
                key: id,
                spec: server.spec,
            });
        }
        for (key, why) in agent.mcp(&choice.launches).skipped {
            choice.launches.retain(|l| l.key != key);
            choice.left_out.push((key, why));
        }
        Ok(Some(choice))
    }
}

impl Job<'_> {
    /// The servers for a turn of `agent` (`Services::mcp_choice`). Each
    /// server left out gets an `MCP_SERVER_FAILED` event that says why.
    pub(super) fn mcp_servers(
        &self,
        agent_name: &str,
        agent: &Agent,
        session: Option<&str>,
    ) -> Result<Option<Vec<McpLaunch>>> {
        let resolved = self.resolved(agent_name, session)?;
        let Some(choice) = self.svc.mcp_choice(&resolved, agent, &self.project.repo)? else {
            return Ok(None);
        };
        for (key, why) in &choice.left_out {
            self.mcp_failed(key, why);
        }
        if !choice.launches.is_empty() {
            let keys: Vec<&str> = choice.launches.iter().map(|l| l.key.as_str()).collect();
            self.note_event(
                "MCP_SERVERS",
                &json!({ "agent": agent_name, "servers": keys }),
            );
        }
        Ok(Some(choice.launches))
    }

    fn mcp_failed(&self, server: &str, reason: &str) {
        self.log(&format!("MCP server {server} left out: {reason}"));
        self.note_event(
            "MCP_SERVER_FAILED",
            &json!({ "server": server, "reason": reason }),
        );
    }
}
