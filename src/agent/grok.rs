//! Grok Build: `grok -p --output-format streaming-json`, resumed with
//! `-r <id>`.
//!
//! `-p` with no prompt reads it from stdin. Headless mode refuses a tool
//! call that needs approval, so a runtime typically passes `--always-approve`
//! in its own args. The stream is one JSON object per line, told apart by
//! `type`: `text` is a chunk of the reply, `tool_call` a call, a completed
//! `tool_call_update` its output, and `end` the session, spend and last
//! message. The session id comes only at the end of a turn that went well.
//! A failed turn ends with `error` and exits with 1. Cost, turns and tokens
//! come from `end` when the CLI reports them.
//!
//! A read-only turn runs in the CLI's `strict` sandbox, without a shell. See
//! [`read_only_args`].

use super::cli::{Lookup, text};
use super::{
    AgentEvent, Driver, Identity, IdentitySource, Turn, TurnResult,
    mcp::{self, GROK_TRUST},
    read_only::{self, Flag, ReadOnly},
};
use crate::mcp::{McpArgs, McpSet};
use crate::settings::AgentSettings;
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf};

pub struct Grok;

/// Where it says who is signed in.
pub(super) const IDENTITY: IdentitySource = IdentitySource::Command {
    args: &["whoami", "--format", "json"],
    read: identity,
};

/// Who is signed in, from `grok whoami --format json`.
fn identity(status: &Value, env: Lookup<'_>) -> Identity {
    if let Some(email) = text(status, "/userInfo/email") {
        return Identity {
            email: Some(email),
            ..Identity::default()
        };
    }
    // An API key has no person behind it. The stored sign-in wins when both
    // are present, as the CLI itself does.
    if env("XAI_API_KEY").is_some() {
        return Identity::key(env("XAI_API_KEY").as_deref());
    }
    Identity::default()
}

/// The flags of a runtime that would give a read-only turn more rights.
const RIGHTS: &[Flag] = &[
    Flag::Alone("--always-approve"),
    Flag::Alone("--yolo"),
    Flag::Alone("--dangerously-skip-permissions"),
    Flag::Alone("--force"),
    Flag::Alone("-f"),
    Flag::Alone("--trust"),
    Flag::One("--permission-mode"),
    Flag::One("--sandbox"),
    Flag::One("--allow"),
    Flag::One("--allowedTools"),
    Flag::One("--allowed-tools"),
    Flag::One("--tools"),
    Flag::One("--add-dir"),
    Flag::One("--plugin-dir"),
    Flag::One("--agent"),
    Flag::One("--agents"),
    Flag::One("--cwd"),
    Flag::Many("--worktree"),
    Flag::Many("-w"),
];

/// The system's directories that the `strict` sandbox lets the CLI read and a
/// review has no use for: they can hold secrets, such as a process's
/// environment.
const SYSTEM: [&str; 9] = [
    "/dev", "/etc", "/private", "/proc", "/run", "/sys", "/tmp", "/var", "/Library",
];

/// What a read-only turn must not read although its sandbox lets it: the
/// CLI's own directory, which has its credentials, and the system's.
fn unread(turn: &ReadOnly, settings: &AgentSettings) -> Vec<PathBuf> {
    let own = crate::setup::config_dir(settings);
    let library = crate::setup::home(settings).map(|home| home.join("Library"));
    let dirs = SYSTEM.iter().map(PathBuf::from).chain(own).chain(library);
    // A rule that forbids wins over all others, so none may hold the worktree.
    dirs.filter(|dir| !turn.worktree.starts_with(dir)).collect()
}

/// The arguments of a read-only turn, checked against grok 2.0.31. Plan mode
/// alone does not do: it refuses every edit but its plan, so also the result.
///
/// - `--tools` leaves only those that read and edit files, so no shell, no
///   subagent and no web. The tools for MCP servers always stay, but
/// - `dontAsk` refuses what no rule allows, and the rules allow the two files
///   of the result.
/// - The `strict` sandbox keeps reads and writes in the worktree and a few
///   directories of the system and the CLI, also through a link. The last rules
///   forbid to read the latter. They hold for searches too.
///
/// A folder that is not trusted brings no hooks, servers, permissions or
/// instructions of the project: see [`Driver::read_only_env`] below.
fn read_only_args(turn: &ReadOnly, settings: &AgentSettings) -> Vec<String> {
    let mut args: Vec<String> = [
        "--sandbox",
        "strict",
        "--permission-mode",
        "dontAsk",
        "--disable-web-search",
        "--tools",
        "read_file,grep,glob,list_dir,write,search_replace",
    ]
    .map(String::from)
    .into();
    for file in read_only::WRITES {
        let file = turn.worktree.join(file);
        args.extend(["--allow".into(), format!("Edit({})", file.display())]);
    }
    for dir in unread(turn, settings) {
        // The first rule is for a search that starts in the directory itself.
        for rule in [
            format!("Read({})", dir.display()),
            format!("Read({}/**)", dir.display()),
        ] {
            args.extend(["--deny".into(), rule]);
        }
    }
    args
}

/// The compact JSON of a tool call's arguments, empty for none.
fn tool_input(arguments: &Value) -> String {
    let s = arguments.to_string();
    if s == "null" || s == "{}" {
        String::new()
    } else {
        s
    }
}

/// The output of a finished tool call, as text.
fn tool_output(message: &Value) -> String {
    let raw = &message["rawOutput"];
    if let Some(text) = raw.as_str() {
        return text.to_owned();
    }
    if !raw.is_null() {
        return raw.to_string();
    }
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| {
                p.as_str()
                    .or_else(|| p["text"].as_str())
                    .or_else(|| p["content"]["text"].as_str())
            })
            .collect::<Vec<_>>()
            .join(""),
        other if !other.is_null() => other.to_string(),
        _ => String::new(),
    }
}

/// Report the session, unless it is the one the turn resumed.
fn session(message: &Value, result: &mut TurnResult) -> Option<AgentEvent> {
    let id = message["sessionId"]
        .as_str()
        .or_else(|| message["session_id"].as_str())?;
    if result.session_id.as_deref() == Some(id) {
        return None;
    }
    result.session_id = Some(id.to_owned());
    Some(AgentEvent::Session(id.to_owned()))
}

/// Spend from the closing `end` line, when the CLI reported it.
fn spend(message: &Value, result: &mut TurnResult) {
    result.cost_usd = message["total_cost_usd"].as_f64();
    result.turns = message["num_turns"].as_u64();
    let usage = &message["usage"];
    result.input_tokens = usage["input_tokens"].as_u64();
    result.output_tokens = usage["output_tokens"].as_u64();
    result.cache_tokens = match (
        usage["cache_read_input_tokens"].as_u64(),
        usage["cache_creation_input_tokens"].as_u64(),
    ) {
        (None, None) => None,
        (read, created) => Some(read.unwrap_or(0) + created.unwrap_or(0)),
    };
    result.duration_ms = message["duration_ms"]
        .as_u64()
        .or_else(|| message["duration_api_ms"].as_u64());
}

/// The text collected so far, as one message, when there is any.
fn message_text(result: &TurnResult) -> Option<AgentEvent> {
    (!result.text.is_empty()).then(|| AgentEvent::Text(result.text.clone()))
}

fn text_chunk(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    let Some(data) = message["data"].as_str().filter(|t| !t.is_empty()) else {
        return Vec::new();
    };
    // `text` is a chunk. Callers take `AgentEvent::Text` for a whole message.
    result.text.push_str(data);
    Vec::new()
}

fn tool_call(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    // Text before a tool call is not the turn's last message.
    let mut events: Vec<AgentEvent> = message_text(result).into_iter().collect();
    result.text.clear();
    let Some(name) = message["toolName"]
        .as_str()
        .or_else(|| message["title"].as_str())
    else {
        return events;
    };
    events.push(AgentEvent::Tool {
        name: name.to_owned(),
        input: tool_input(&message["rawInput"]),
        id: message["toolCallId"].as_str().map(str::to_owned),
    });
    events
}

fn tool_result(message: &Value) -> Vec<AgentEvent> {
    let status = message["status"].as_str();
    if status != Some("completed") && status != Some("failed") {
        return Vec::new();
    }
    let output = tool_output(message);
    if output.is_empty() {
        return Vec::new();
    }
    vec![AgentEvent::ToolResult {
        output,
        id: message["toolCallId"].as_str().map(str::to_owned),
    }]
}

fn ended(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    spend(message, result);
    let mut events: Vec<AgentEvent> = message_text(result).into_iter().collect();
    if let Some(error) = message["error"].as_str() {
        result.is_error = true;
        error.clone_into(&mut result.text);
    }
    events.extend(session(message, result));
    events
}

fn failed(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    let events: Vec<AgentEvent> = message_text(result).into_iter().collect();
    result.is_error = true;
    if let Some(text) = message["message"].as_str() {
        text.clone_into(&mut result.text);
    }
    events
}

impl Driver for Grok {
    fn args(&self, turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String> {
        // In a sandbox it starts itself again, and finds nothing left of a
        // prompt that `-p` read from stdin.
        let prompt: &[&str] = match turn.read_only {
            Some(_) => &["--prompt-file", "/dev/stdin"],
            None => &["-p"],
        };
        let format = ["--output-format", "streaming-json"];
        let mut args: Vec<String> = [prompt, &format]
            .concat()
            .into_iter()
            .map(String::from)
            .collect();
        if let Some(model) = &settings.model {
            args.extend(["-m".into(), model.clone()]);
        }
        if let Some(session) = turn.session {
            args.extend(["-r".into(), session.to_owned()]);
        }
        args.extend(read_only::own_args(turn, settings, RIGHTS));
        // After the runtime's own args, so the profile's effort wins over one
        // a runtime set in `args`. grok 2.0.31 accepts `low`, `medium`,
        // `high`, `xhigh` and `max`.
        if let Some(effort) = settings.reasoning_effort {
            args.extend(["--reasoning-effort".into(), effort.as_str().to_owned()]);
        }
        if let Some(read_only) = turn.read_only {
            args.extend(read_only_args(read_only, settings));
        }
        args
    }

    fn read_only_env(&self) -> BTreeMap<String, String> {
        // Over the turn's MCP servers, which lift the trust. They come from a
        // file of the project, so a read-only turn goes without them.
        BTreeMap::from([(GROK_TRUST.to_owned(), "1".to_owned())])
    }

    fn mcp(&self, set: &McpSet) -> McpArgs {
        mcp::grok(&set.launches, set.exclusive)
    }

    fn parse(&self, line: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        let Some(message) = serde_json::from_str::<Value>(line).ok() else {
            return Vec::new();
        };
        match message["type"].as_str() {
            Some("text") => text_chunk(&message, result),
            Some("tool_call") => tool_call(&message, result),
            Some("tool_call_update") => tool_result(&message),
            Some("end") => ended(&message, result),
            Some("error") => failed(&message, result),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agent::{Agent, Workplace},
        process::Exit,
        settings::{DriverKind, ReasoningEffort},
    };
    use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

    #[test]
    fn builds_new_and_resumed_turns() {
        let mut settings = AgentSettings::bare(DriverKind::Grok, "grok");
        let new = Turn {
            prompt: "x",
            ..Turn::default()
        };
        let print = ["-p", "--output-format", "streaming-json"];
        assert_eq!(Grok.args(&new, &settings), print);

        settings.model = Some("grok-4.6".into());
        settings.args = vec!["--always-approve".into()];
        settings.reasoning_effort = Some(ReasoningEffort::High);
        let resumed = Turn {
            session: Some("sess-1"),
            ..new
        };
        let more = ["-m", "grok-4.6", "-r", "sess-1", "--always-approve"];
        let more = [&more[..], &["--reasoning-effort", "high"]].concat();
        assert_eq!(
            Grok.args(&resumed, &settings),
            [&print[..], &more[..]].concat()
        );
    }

    #[test]
    fn max_effort_is_passed_as_max() {
        let mut settings = AgentSettings::bare(DriverKind::Grok, "grok");
        settings.reasoning_effort = Some(ReasoningEffort::Max);
        let args = Grok.args(&Turn::default(), &settings);
        assert_eq!(args.last().map(String::as_str), Some("max"));
    }

    /// A read-only turn in `/w`, of a CLI whose home is `/h/grok`.
    fn read_only_args_of(own: &[&str]) -> Vec<String> {
        let mut settings = AgentSettings::bare(DriverKind::Grok, "grok");
        settings.args = own.iter().map(ToString::to_string).collect();
        settings.env.insert("GROK_HOME".into(), "/h/grok".into());
        settings.env.insert("HOME".into(), "/h".into());
        let read_only = ReadOnly::new("/w".as_ref(), "/g".as_ref());
        let turn = Turn {
            session: Some("sess-1"),
            read_only: Some(&read_only),
            ..Turn::default()
        };
        Grok.args(&turn, &settings)
    }

    #[test]
    fn a_read_only_turn_has_no_shell_and_can_only_write_its_result() {
        let args = read_only_args_of(&["--always-approve", "--allow", "Bash", "--no-memory"]);
        let start = ["--prompt-file", "/dev/stdin", "--output-format"];
        assert_eq!(args[..3], start);
        let rest = [
            "-r",
            "sess-1",
            "--no-memory",
            "--sandbox",
            "strict",
            "--permission-mode",
            "dontAsk",
            "--disable-web-search",
            "--tools",
            "read_file,grep,glob,list_dir,write,search_replace",
            "--allow",
            "Edit(/w/.amaru/review.md)",
            "--allow",
            "Edit(/w/.amaru/result.json)",
        ];
        assert_eq!(args[4..4 + rest.len()], rest);
        for dir in ["/h/grok", "/proc", "/h/Library"] {
            let (itself, within) = (format!("Read({dir})"), format!("Read({dir}/**)"));
            let rules = ["--deny", &itself, "--deny", &within];
            assert!(args.windows(4).any(|four| four == rules), "{dir}: {args:?}");
        }
    }

    #[test]
    fn a_read_only_turn_can_read_a_worktree_in_a_directory_of_the_system() {
        let settings = AgentSettings::bare(DriverKind::Grok, "grok");
        let turn = ReadOnly {
            worktree: "/var/lib/amaru/w".into(),
            git_dir: "/g".into(),
        };
        let unread = unread(&turn, &settings);
        assert!(!unread.contains(&"/var".into()), "{unread:?}");
        assert!(unread.contains(&"/proc".into()), "{unread:?}");
    }

    /// A profile's one server, `docs-mcp`.
    fn docs_server() -> McpSet {
        use crate::mcp::{McpLaunch, McpServerSpec};
        McpSet {
            launches: vec![McpLaunch {
                key: "docs".into(),
                spec: McpServerSpec {
                    command: "docs-mcp".into(),
                    ..McpServerSpec::default()
                },
            }],
            exclusive: true,
            gateway: false,
        }
    }

    /// The servers come from a file of the project, next to its hooks.
    #[tokio::test]
    async fn only_a_turn_with_all_rights_trusts_the_folder_for_its_servers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        crate::process::capture("git", &["init", "-q"], root, Duration::from_secs(10))
            .await
            .unwrap();
        let (set, read_only) = (docs_server(), ReadOnly::new(root, root));
        for (read_only, trust) in [(None, "0"), (Some(&read_only), "1")] {
            let turn = Turn {
                prompt: "do it",
                mcp: Some(&set),
                read_only,
                ..Turn::default()
            };
            let script = "cp .grok/config.toml seen.toml; echo $GROK_FOLDER_TRUST > trust";
            run_turn(root, script, &turn).await;
            let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
            assert_eq!(read("trust").trim(), trust);
            assert!(read("seen.toml").contains("docs-mcp"));
            assert!(
                !root.join(mcp::GROK_FILE).exists(),
                "it goes after the turn"
            );
        }
    }

    /// Recorded from grok 2.0.31 `--output-format streaming-json`, with a line
    /// a tool let through. One reply is split over two `text` lines.
    const STREAM: &str = r#"{"type":"thought","data":"Looking."}
hi
{"type":"text","data":"Let me "}
{"type":"text","data":"look."}
{"type":"tool_call","toolCallId":"call_1","title":"Read","kind":"read","status":"in_progress","toolName":"read_file","rawInput":{"path":"src/main.rs"},"content":[],"locations":[]}
{"type":"tool_call_update","toolCallId":"call_1","status":"in_progress","content":[],"locations":[]}
{"type":"tool_call_update","toolCallId":"call_1","status":"completed","content":[],"rawOutput":{"lines":42},"locations":[]}
{"type":"tool_call","toolCallId":"call_2","title":"Read","kind":"read","status":"in_progress","toolName":"read_file","rawInput":{"path":"missing.rs"},"content":[],"locations":[]}
{"type":"tool_call_update","toolCallId":"call_2","status":"failed","content":[{"type":"content","content":{"type":"text","text":"File not found"}}]}
{"type":"text","data":"Done."}
{"type":"usage","messageId":"resp_1","stopReason":"end_turn","usage":{"input_tokens":8,"output_tokens":2}}
{"type":"end","stopReason":"end_turn","sessionId":"sess-1","requestId":"req-1","cwd":"/repo","num_turns":2,"total_cost_usd":0.01,"usage":{"input_tokens":812,"output_tokens":45,"cache_read_input_tokens":10,"cache_creation_input_tokens":2},"duration_ms":1200}"#;

    fn parse(stream: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        stream
            .lines()
            .flat_map(|line| Grok.parse(line, result))
            .collect()
    }

    fn tool(input: &str, id: &str) -> AgentEvent {
        AgentEvent::Tool {
            name: "read_file".into(),
            input: input.into(),
            id: Some(id.into()),
        }
    }

    #[test]
    fn reports_text_tools_results_and_the_session() {
        let mut result = TurnResult::default();
        assert_eq!(
            parse(STREAM, &mut result),
            [
                AgentEvent::Text("Let me look.".into()),
                tool(r#"{"path":"src/main.rs"}"#, "call_1"),
                AgentEvent::ToolResult {
                    output: r#"{"lines":42}"#.into(),
                    id: Some("call_1".into()),
                },
                tool(r#"{"path":"missing.rs"}"#, "call_2"),
                AgentEvent::ToolResult {
                    output: "File not found".into(),
                    id: Some("call_2".into()),
                },
                AgentEvent::Text("Done.".into()),
                AgentEvent::Session("sess-1".into()),
            ]
        );
        assert_eq!(result.text, "Done.");
        assert!(!result.is_error);
    }

    #[test]
    fn reports_the_spend_of_the_recorded_stream() {
        let mut result = TurnResult::default();
        parse(STREAM, &mut result);
        // Cache tokens are the read and creation counts added together.
        assert_eq!(
            (
                result.session_id.as_deref(),
                result.cost_usd,
                result.turns,
                result.input_tokens,
                result.output_tokens,
                result.cache_tokens,
                result.duration_ms,
            ),
            (
                Some("sess-1"),
                Some(0.01),
                Some(2),
                Some(812),
                Some(45),
                Some(12),
                Some(1200),
            )
        );
    }

    #[test]
    fn a_resumed_session_is_not_reported_again() {
        let mut result = TurnResult {
            session_id: Some("sess-1".into()),
            ..TurnResult::default()
        };
        let events = parse(STREAM, &mut result);
        assert!(!events.iter().any(|e| matches!(e, AgentEvent::Session(_))));
        assert_eq!(result.session_id.as_deref(), Some("sess-1"));
    }

    #[test]
    fn an_error_line_fails_the_turn() {
        let mut result = TurnResult::default();
        let line = r#"{"type":"error","message":"Couldn't start session: not signed in"}"#;
        assert!(parse(line, &mut result).is_empty());
        assert!(result.is_error);
        assert_eq!(result.text, "Couldn't start session: not signed in");
        assert_eq!(result.session_id, None);
        assert_eq!((result.cost_usd, result.turns), (None, None));
    }

    #[test]
    fn whoami_json_names_the_account() {
        let status = serde_json::json!({
            "isAuthenticated": true,
            "userInfo": { "email": "person@example.com" }
        });
        let found = identity(&status, &|_| None);
        assert_eq!(found.email.as_deref(), Some("person@example.com"));
        let key = identity(&serde_json::json!({}), &|name| {
            (name == "XAI_API_KEY").then(|| "xai-made-up-key-wxyz".into())
        });
        assert!(key.api_key);
        assert_eq!(key.key_end.as_deref(), Some("wxyz"));
    }

    /// A turn of a CLI that runs `script`.
    async fn run(dir: &Path, script: &str) -> TurnResult {
        let turn = Turn {
            prompt: "do it",
            ..Turn::default()
        };
        run_turn(dir, script, &turn).await
    }

    async fn run_turn(dir: &Path, script: &str, turn: &Turn<'_>) -> TurnResult {
        let file = dir.join("fake-grok");
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = AgentSettings::bare(DriverKind::Grok, &file.display().to_string());
        let place = Workplace::new(dir, Duration::from_secs(20));
        Agent::new(settings)
            .run(turn, place, &mut |_| {})
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn exit_code_1_fails_the_turn_and_stderr_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let said = r#"{"type":"text","data":"Let me look."}"#;
        let script = format!(
            "cat >/dev/null\necho '{said}'\necho '{{\"type\":\"error\",\"message\":\"fetch failed\"}}'\necho 'error: fetch failed' >&2\nexit 1"
        );
        let result = run(dir.path(), &script).await;
        assert_eq!(result.exit, Some(Exit::Code(1)));
        assert!(!result.succeeded());
        assert!(result.is_error);
        assert_eq!(result.text, "fetch failed");
        assert!(result.stderr.contains("fetch failed"));
        assert_eq!(result.session_id, None);
    }
}
