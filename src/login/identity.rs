//! Whose sign-in an account has, asked where its CLI says
//! ([`DriverKind::identity`](crate::settings::DriverKind::identity)). Only for the page: readiness never
//! asks, and nothing decides on access by it.

use super::{LoginStatus, STATUS_TIMEOUT, command, env_value, status};
use crate::{
    agent::{Identity, IdentitySource},
    settings::AgentSettings,
};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::process::Stdio;

/// The agent's status and, when it is signed in, as whom.
pub async fn account_status(agent: &AgentSettings) -> LoginStatus {
    let mut found = status(agent).await;
    if found.signed_in == Some(true) {
        // Without it the page shows the account as before: signed in.
        found.identity = read(agent).await.unwrap_or_else(|e| {
            crate::scheduler::log(&format!(
                "cannot tell who signed {} in: {e:#}",
                agent.command
            ));
            Identity::default()
        });
    }
    found
}

/// Errors say what failed and never what was read, which holds tokens and an
/// email address.
async fn read(agent: &AgentSettings) -> Result<Identity> {
    match agent.driver.identity() {
        None => Ok(Identity::default()),
        Some(IdentitySource::Command { args, read }) => {
            let json = run(agent, args).await?;
            Ok(read(&json, &|name| env_value(agent, name)))
        }
        Some(IdentitySource::File { name, read }) => {
            let path = crate::setup::config_dir(agent)
                .context("HOME is not set")?
                .join(name);
            match tokio::fs::read(&path).await {
                Ok(bytes) => Ok(read(&parse(&bytes)?)),
                // The credentials are elsewhere, such as in a keyring.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Identity::default()),
                Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
            }
        }
    }
}

async fn run(agent: &AgentSettings, args: &[&str]) -> Result<Value> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let line = args.join(" ");
    let output = command(agent, &args).stdin(Stdio::null()).output();
    let out = tokio::time::timeout(STATUS_TIMEOUT, output)
        .await
        .with_context(|| format!("{line} did not answer in time"))?
        .with_context(|| format!("cannot run {line}"))?;
    if !out.status.success() {
        bail!("{line} ended with {}", out.status);
    }
    parse(&out.stdout)
}

fn parse(bytes: &[u8]) -> Result<Value> {
    match serde_json::from_slice(bytes) {
        Ok(value) => Ok(value),
        Err(_) => bail!("the answer is not JSON"),
    }
}
