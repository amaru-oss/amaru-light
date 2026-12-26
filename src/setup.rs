//! Preparing the agent CLIs before the daemon starts work.
//!
//! Each agent can name setup steps (argument lists for its command, such as
//! installing a plugin) and an instructions resource that becomes the CLI's own
//! `CLAUDE.md` or `AGENTS.md`. Both run at every start, because the home
//! directory that holds them is usually a volume that outlives the image.
//! A failure is reported and the daemon starts anyway: an agent without a
//! plugin can still work, and the next start tries again.

use crate::{
    agent::Instructions,
    lifecycle::Services,
    process::{self, Exit, Spec},
    settings::AgentSettings,
};
use anyhow::{Context, Result, bail};
use std::{path::PathBuf, time::Duration};

/// How long one setup step may take.
const STEP_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Prepare every agent; return how many steps failed. Each step and each
/// failure is reported on stderr.
pub async fn prepare(svc: &Services) -> usize {
    let mut failed = 0;
    for (name, agent) in &svc.settings.daemon.agents {
        let text = svc.store.instructions(agent);
        failed += prepare_agent(name, agent, text, &mut |line| {
            eprintln!("{line}");
        })
        .await;
    }
    failed
}

/// Prepare one agent, passing each report line to `report`; return how
/// many steps failed. `instructions` is the text of its resource, or why that
/// could not be read (`Store::instructions`).
pub async fn prepare_agent(
    name: &str,
    agent: &AgentSettings,
    instructions: Result<Option<String>>,
    report: &mut (dyn FnMut(String) + Send),
) -> usize {
    let mut failed = 0;
    let installed =
        instructions.and_then(|text| text.map(|t| install_instructions(agent, &t)).transpose());
    match installed {
        Ok(None) => {}
        Ok(Some(target)) => report(format!(
            "setup {name}: instructions -> {}",
            target.display()
        )),
        Err(e) => {
            report(format!("setup {name}: instructions failed: {e:#}"));
            failed += 1;
        }
    }
    for args in &agent.setup {
        let line = format!("{} {}", agent.command, args.join(" "));
        match run_step(agent, args).await {
            Ok(()) => report(format!("setup {name}: ok: {line}")),
            Err(e) => {
                report(format!("setup {name}: failed: {line}: {e:#}"));
                failed += 1;
            }
        }
    }
    failed
}

async fn run_step(agent: &AgentSettings, args: &[String]) -> Result<()> {
    let spec = Spec {
        program: agent.command.clone(),
        args: args.to_vec(),
        env: agent.env.clone(),
        cwd: home(agent).unwrap_or_else(std::env::temp_dir),
        timeout: STEP_TIMEOUT,
        ..Spec::default()
    };
    let mut text = String::new();
    let output = process::run(&spec, None, &mut |line| {
        text.push_str(line);
        text.push('\n');
    })
    .await?;
    match output.exit {
        Exit::Code(0) => Ok(()),
        exit => {
            let detail = format!("{}\n{}", text.trim(), output.stderr.trim());
            bail!("{exit:?}: {}", process::tail(detail.trim(), 2_000))
        }
    }
}

/// Write the instructions to where the CLI reads its user-wide ones, unless
/// they are already there. Return that path.
pub fn install_instructions(agent: &AgentSettings, text: &str) -> Result<PathBuf> {
    let target = instructions_path(agent)?;
    // A resource is kept without its last line break.
    let text = format!("{}\n", text.trim_end());
    if std::fs::read(&target).ok().as_deref() == Some(text.as_bytes()) {
        return Ok(target);
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    std::fs::write(&target, text).with_context(|| format!("cannot write {}", target.display()))?;
    Ok(target)
}

/// The CLI's user-wide instructions file. The agent's `env` wins over the
/// daemon's environment, as it does for the CLI itself.
pub fn instructions_path(agent: &AgentSettings) -> Result<PathBuf> {
    let dir =
        config_dir(agent).context("HOME is not set, so the instructions have nowhere to go")?;
    Ok(dir.join(agent.driver.cli().instructions.file))
}

/// The directory of the CLI's user-wide instructions; none without a home.
pub(crate) fn config_dir(agent: &AgentSettings) -> Option<PathBuf> {
    let Instructions { variable, dir, .. } = agent.driver.cli().instructions;
    variable
        .and_then(|v| variable_of(agent, v))
        .or_else(|| Some(home(agent)?.join(dir)))
}

/// The home directory the CLI sees.
pub(crate) fn home(agent: &AgentSettings) -> Option<PathBuf> {
    variable_of(agent, "HOME")
}

/// A non-empty variable as the CLI sees it: the agent's `env` first.
fn variable_of(agent: &AgentSettings, name: &str) -> Option<PathBuf> {
    agent
        .env
        .get(name)
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os(name))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests;
