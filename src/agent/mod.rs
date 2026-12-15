//! Driving agent CLIs as resumable, streaming sessions.
//!
//! The daemon starts one session per ticket and resumes it for every later
//! step, so the agent keeps its context: the code it read, the plan it made
//! and the feedback it already handled.

mod bob;
mod claude;
mod codex;
pub mod mcp;
mod opencode;

use crate::{
    mcp::{McpArgs, McpLaunch},
    process::{self, Cancel, Exit, Spec},
    settings::{AgentSettings, DriverKind},
};
use anyhow::Result;
use std::{collections::BTreeMap, path::Path, time::Duration};

/// One request to the agent.
#[derive(Clone, Copy, Debug)]
pub struct Turn<'a> {
    pub prompt: &'a str,
    /// Resume this session instead of starting a new one.
    pub session: Option<&'a str>,
    /// The MCP servers of the turn's profile, exactly; `None` leaves the
    /// CLI with whatever its own configuration has.
    pub mcp: Option<&'a [McpLaunch]>,
}

/// What the agent reported while it worked.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    Session(String),
    Text(String),
    Tool {
        name: String,
        input: String,
        /// Pairs the result with the right call when calls run in parallel.
        id: Option<String>,
    },
    ToolResult {
        output: String,
        /// Matches the `id` on the `Tool` this result belongs to.
        id: Option<String>,
    },
    /// The CLI is retrying, for example reconnecting to the model. Not progress.
    Retry(String),
    /// An MCP server the CLI could not connect to, and the status it gave.
    McpFailed {
        server: String,
        status: String,
    },
    Finished,
}

/// The end of a turn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnResult {
    pub session_id: Option<String>,
    /// The agent's last message.
    pub text: String,
    /// The CLI reported a failure inside the session.
    pub is_error: bool,
    pub cost_usd: Option<f64>,
    pub turns: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_tokens: Option<u64>,
    pub model: Option<String>,
    pub duration_ms: Option<u64>,
    /// How the process ended; `None` until it has.
    pub exit: Option<Exit>,
    pub stderr: String,
    /// The latest retry notice, such as `Reconnecting... waiting for network`.
    pub retry: Option<String>,
}

impl TurnResult {
    /// The process exited cleanly and the CLI reported no error.
    pub fn succeeded(&self) -> bool {
        self.exit == Some(Exit::Code(0)) && !self.is_error
    }
}

/// How to talk to one agent CLI.
pub trait Driver: Send + Sync {
    /// Arguments for a turn; the prompt goes to stdin.
    fn args(&self, turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String>;
    /// Read one line of the CLI's JSON stream.
    fn parse(&self, line: &str, result: &mut TurnResult) -> Vec<AgentEvent>;
    /// Environment variables the driver sets from the settings, under the
    /// agent's own `env`.
    fn env(&self, _settings: &AgentSettings) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    /// What the CLI needs for `servers`. The driver's `args` adds the
    /// arguments; the turn sets the variables and writes the files.
    fn mcp(&self, servers: &[McpLaunch]) -> McpArgs {
        mcp::unsupported(servers, "this runtime takes no MCP servers from Amaru")
    }
}

/// The MCP arguments of a turn, for a driver's `args`.
fn mcp_args(driver: &dyn Driver, turn: &Turn<'_>) -> Vec<String> {
    turn.mcp.map(|s| driver.mcp(s).args).unwrap_or_default()
}

/// A configured agent CLI.
pub struct Agent {
    settings: AgentSettings,
    driver: Box<dyn Driver>,
}

impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent")
            .field("command", &self.settings.command)
            .finish_non_exhaustive()
    }
}

/// Where a turn runs and how long it may take.
#[derive(Clone, Debug)]
pub struct Workplace<'a> {
    pub cwd: &'a Path,
    pub timeout: Duration,
    /// Stop the turn once the agent prints nothing for this long.
    pub idle: Option<Duration>,
    pub cancel: Option<Cancel>,
}

impl Agent {
    pub fn new(settings: AgentSettings) -> Self {
        let driver: Box<dyn Driver> = match settings.driver {
            DriverKind::Claude => Box::new(claude::Claude),
            DriverKind::Codex => Box::new(codex::Codex),
            DriverKind::Bob => Box::<bob::Bob>::default(),
            DriverKind::OpenCode => Box::new(opencode::OpenCode),
        };
        Self { settings, driver }
    }

    /// What the CLI gets for `servers`, and the servers it cannot take.
    pub fn mcp(&self, servers: &[McpLaunch]) -> McpArgs {
        self.driver.mcp(servers)
    }

    /// The process of a turn, and the MCP files it reads.
    fn spec(&self, turn: &Turn<'_>, place: &Workplace<'_>) -> (Spec, Vec<(String, String)>) {
        let mut env = self.driver.env(&self.settings);
        let mcp = turn.mcp.map(|s| self.driver.mcp(s)).unwrap_or_default();
        env.extend(mcp.env);
        env.extend(self.settings.env.clone());
        let spec = Spec {
            program: self.settings.command.clone(),
            args: self.driver.args(turn, &self.settings),
            env,
            cwd: place.cwd.to_path_buf(),
            stdin: Some(turn.prompt.to_owned()),
            timeout: place.timeout,
            idle: place.idle,
        };
        (spec, mcp.files)
    }

    /// Run one turn, passing each event to `on_event` as it arrives.
    pub async fn run(
        &self,
        turn: &Turn<'_>,
        place: Workplace<'_>,
        on_event: &mut (dyn FnMut(&AgentEvent) + Send),
    ) -> Result<TurnResult> {
        let (spec, files) = self.spec(turn, &place);
        write_files(place.cwd, &files).await?;
        let mut result = TurnResult {
            session_id: turn.session.map(str::to_owned),
            ..TurnResult::default()
        };
        let output = process::run_watched(&spec, place.cancel, &mut |line| {
            let events = self.driver.parse(line, &mut result);
            let is_progress = !events.iter().any(|e| matches!(e, AgentEvent::Retry(_)));
            for event in &events {
                on_event(event);
            }
            is_progress
        })
        .await;
        remove_files(place.cwd, &files).await;
        let output = output?;
        result.exit = Some(output.exit);
        result.stderr = output.stderr;
        Ok(result)
    }
}

/// Write the files a turn's CLI reads, readable by the owner only.
async fn write_files(cwd: &Path, files: &[(String, String)]) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for (path, content) in files {
        let path = cwd.join(path);
        if let Some(dir) = path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        tokio::fs::write(&path, content).await?;
        tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).await?;
    }
    Ok(())
}

/// Remove them after the turn. A file left behind holds no secret value
/// (only references), sits in the Git-ignored `.amaru/`, and the next
/// turn writes it again, so a failure only goes to the log.
async fn remove_files(cwd: &Path, files: &[(String, String)]) {
    for (path, _) in files {
        let path = cwd.join(path);
        if let Err(e) = tokio::fs::remove_file(&path).await {
            crate::scheduler::log(&format!("cannot remove {}: {e}", path.display()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A fake CLI that echoes its arguments and prompt as Claude stream-json.
    const FAKE: &str = r#"prompt=$(cat); printf '{"type":"system","subtype":"init","session_id":"s-1"}\n'; printf '{"type":"assistant","message":{"content":[{"type":"text","text":"%s"}]}}\n' "$prompt"; printf '{"type":"result","is_error":false,"result":"args: %s","session_id":"s-1","num_turns":2}\n' "$*""#;

    fn fake_claude(dir: &Path) -> Agent {
        let script = dir.join("fake-claude");
        std::fs::write(&script, format!("#!/bin/sh\n{FAKE}\n")).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&script, mode).unwrap();
        Agent::new(AgentSettings {
            driver: DriverKind::Claude,
            command: script.to_string_lossy().into_owned(),
            args: vec![],
            model: None,
            env: BTreeMap::new(),
            login: None,
            login_with_key: None,
            login_status: None,
            setup: Vec::new(),
            instructions: None,
            install: None,
            uninstall: None,
            logout: None,
        })
    }

    #[tokio::test]
    async fn runs_a_turn_and_collects_events() {
        let dir = tempfile::tempdir().unwrap();
        let agent = fake_claude(dir.path());
        let mut events = Vec::new();
        let place = Workplace {
            cwd: dir.path(),
            timeout: Duration::from_secs(10),
            idle: None,
            cancel: None,
        };
        let turn = Turn {
            prompt: "do it",
            session: Some("s-1"),
            mcp: None,
        };
        let result = agent
            .run(&turn, place, &mut |e| events.push(e.clone()))
            .await
            .unwrap();
        assert!(result.succeeded());
        assert_eq!(result.session_id.as_deref(), Some("s-1"));
        assert!(result.text.contains("--resume s-1"));
        assert_eq!(result.turns, Some(2));
        assert_eq!(events[0], AgentEvent::Session("s-1".into()));
        assert_eq!(events[1], AgentEvent::Text("do it".into()));
        assert_eq!(events[2], AgentEvent::Finished);
    }
}
