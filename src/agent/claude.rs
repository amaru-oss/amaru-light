//! Claude Code: `claude -p --output-format stream-json`.

use super::cli::{Lookup, text};
use super::{
    AgentEvent, Cli, Driver, Identity, IdentitySource, Instructions, Limit, Refusal, Turn,
    TurnResult, limit,
    read_only::{self, Flag},
};
use crate::mcp::{McpArgs, McpSet};
use crate::settings::AgentSettings;
use serde_json::Value;

pub struct Claude;

pub(super) const CLI: Cli = Cli {
    name: "claude",
    vendor: "Anthropic",
    package: "@anthropic-ai/claude-code",
    notice: Some(
        "Claude Code is Anthropic's software; its use is subject to Anthropic's terms \
         (https://code.claude.com/docs/en/legal-and-compliance).",
    ),
    login: &["auth", "login"],
    // It reads a key from `ANTHROPIC_API_KEY` instead.
    key_login: &[],
    status: &["auth", "status", "--text"],
    signed_out: None,
    identity: Some(IdentitySource::Command {
        args: &["auth", "status", "--json"],
        read: identity,
    }),
    logout: &["auth", "logout"],
    account_variable: "CLAUDE_CONFIG_DIR",
    instructions: Instructions {
        variable: Some("CLAUDE_CONFIG_DIR"),
        dir: ".claude",
        file: "CLAUDE.md",
    },
    reasoning_effort: true,
    endpoint: false,
    read_only: Some(&[Refusal {
        says: "unknown option '--restricted'",
        advice: "this version of Claude Code has no restricted mode, and an update on the Agents page adds it",
    }]),
    cloud: &["CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_BEDROCK"],
    driver: || Box::new(Claude),
};

/// Who is signed in, from `claude auth status --json`.
fn identity(status: &Value, env: Lookup<'_>) -> Identity {
    const KEY: &str = "ANTHROPIC_API_KEY";
    // The key is used instead of a stored sign-in, so an email is not its own.
    if text(status, "/apiKeySource").as_deref() == Some(KEY) {
        return Identity::key(env(KEY).as_deref());
    }
    Identity {
        email: text(status, "/email"),
        organization: text(status, "/orgName"),
        plan: text(status, "/subscriptionType"),
        api_key: status["authMethod"] == "api_key",
        key_end: None,
    }
}

/// The flags of a runtime that would give a read-only turn more rights.
const RIGHTS: &[Flag] = &[
    Flag::Alone("--dangerously-skip-permissions"),
    Flag::Alone("--allow-dangerously-skip-permissions"),
    Flag::One("--permission-mode"),
    Flag::One("--permission-prompt-tool"),
    Flag::Many("--allowedTools"),
    Flag::Many("--allowed-tools"),
    Flag::Many("--tools"),
    Flag::Many("--add-dir"),
];

/// The arguments of a read-only turn. `--restricted` leaves out the user's
/// and the project's settings files, with their hooks and permissions, and
/// keeps the file tools in the worktree; there is no shell. Tools that no rule
/// allows are refused instead of asked about. `--restricted` leaves out
/// `CLAUDE.md` files too, so the user-wide one, which the operator wrote, is
/// given again.
fn read_only_args(turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String> {
    let mut args: Vec<String> = ["--restricted", "--strict-mcp-config"]
        .map(String::from)
        .into();
    if let Ok(file) = crate::setup::instructions_path(settings)
        && file.is_file()
    {
        let file = file.display().to_string();
        args.extend(["--append-system-prompt-file".into(), file]);
    }
    args.extend(
        [
            "--tools",
            "Read,Grep,Glob,Write,Edit",
            "--permission-mode",
            "dontAsk",
            "--allowedTools",
        ]
        .map(String::from),
    );
    args.extend(read_only::WRITES.map(|file| format!("Edit(/{file})")));
    let servers = turn.mcp.iter().flat_map(|set| &set.launches);
    args.extend(servers.map(|s| format!("mcp__{}", s.key)));
    args
}

fn tool_input_summary(name: &str, input: &Value) -> String {
    match name {
        "Bash" => input["command"].as_str().unwrap_or_default().to_owned(),
        "Read" | "Write" | "Edit" => input["file_path"].as_str().unwrap_or_default().to_owned(),
        _ => {
            let s = input.to_string();
            if s == "null" || s == "{}" {
                String::new()
            } else {
                s
            }
        }
    }
}

fn assistant_events(message: &Value) -> Vec<AgentEvent> {
    let Some(content) = message["message"]["content"].as_array() else {
        return Vec::new();
    };
    content
        .iter()
        .filter_map(|part| match part["type"].as_str() {
            Some("text") => part["text"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(|t| AgentEvent::Text(t.to_owned())),
            Some("tool_use") => part["name"].as_str().map(|n| AgentEvent::Tool {
                name: n.to_owned(),
                input: tool_input_summary(n, &part["input"]),
                id: part["id"].as_str().map(str::to_owned),
            }),
            _ => None,
        })
        .collect()
}

fn user_events(message: &Value) -> Vec<AgentEvent> {
    let Some(content) = message["message"]["content"].as_array() else {
        return Vec::new();
    };
    content
        .iter()
        .filter_map(|part| {
            if part["type"].as_str() != Some("tool_result") {
                return None;
            }
            let output = part["content"]
                .as_str()
                .or_else(|| {
                    part["content"]
                        .as_array()
                        .and_then(|a| a.first()?.get("text")?.as_str())
                })
                .unwrap_or_default();
            if output.is_empty() {
                return None;
            }
            Some(AgentEvent::ToolResult {
                output: output.to_owned(),
                id: part["tool_use_id"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

fn finish(message: &Value, result: &mut TurnResult) -> AgentEvent {
    if let Some(id) = message["session_id"].as_str() {
        result.session_id = Some(id.to_owned());
    }
    result.text = message["result"].as_str().unwrap_or_default().to_owned();
    result.is_error = message["is_error"].as_bool().unwrap_or(false);
    // The event's time is exact, the text's is rounded.
    let event = result.limit.take().and_then(|l| l.resets_at);
    if result.is_error {
        result.limit = limit::claude(&result.text, chrono::Utc::now()).map(|l| Limit {
            resets_at: event.or(l.resets_at),
            ..l
        });
    }
    result.cost_usd = message["total_cost_usd"].as_f64();
    result.turns = message["num_turns"].as_u64();
    let usage = &message["usage"];
    result.input_tokens = usage["input_tokens"].as_u64();
    result.output_tokens = usage["output_tokens"].as_u64();
    result.cache_tokens = usage["cache_read_input_tokens"]
        .as_u64()
        .or_else(|| usage["cache_creation_input_tokens"].as_u64());
    result.model = message["model"].as_str().map(str::to_owned);
    result.duration_ms = message["duration_api_ms"].as_u64();
    // On `--resume`, `total_cost_usd` and `duration_api_ms` cover the whole
    // session so far, while `num_turns` and `usage` cover this call.
    result.session_totals = true;
    AgentEvent::Finished
}

/// The limit a `rate_limit_event` reports. Only a refusal is one, and not
/// when the account goes on with usage it pays for.
fn refused(event: &Value) -> Option<Limit> {
    let info = &event["rate_limit_info"];
    let pays = info["isUsingOverage"] == true
        || matches!(
            info["overageStatus"].as_str(),
            Some("allowed" | "allowed_warning")
        );
    if info["status"] != "rejected" || pays {
        return None;
    }
    let resets_at = info["resetsAt"].as_i64();
    Some(Limit {
        message: "the usage limit was reached".into(),
        resets_at: resets_at.and_then(|s| limit::from_epoch(s, chrono::Utc::now())),
    })
}

/// The MCP servers that did not connect, from the `init` message.
fn mcp_failures(init: &Value) -> Vec<AgentEvent> {
    let Some(servers) = init["mcp_servers"].as_array() else {
        return Vec::new();
    };
    servers
        .iter()
        .filter(|s| s["status"] != "connected" && s["status"] != "pending")
        .filter_map(|s| {
            Some(AgentEvent::McpFailed {
                server: s["name"].as_str()?.to_owned(),
                status: s["status"].as_str().unwrap_or("unknown").to_owned(),
            })
        })
        .collect()
}

impl Driver for Claude {
    fn args(&self, turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String> {
        let mut args: Vec<String> = ["-p", "--output-format", "stream-json", "--verbose"]
            .map(String::from)
            .into();
        if let Some(model) = &settings.model {
            args.extend(["--model".into(), model.clone()]);
        }
        if let Some(session) = turn.session {
            args.extend(["--resume".into(), session.to_owned()]);
        }
        args.extend(super::mcp_args(self, turn));
        args.extend(read_only::own_args(turn, settings, RIGHTS));
        // After the runtime's own args, so the profile's effort wins over one
        // a runtime set in `args`. Claude Code takes `--effort <level>`.
        if let Some(effort) = settings.reasoning_effort {
            args.extend(["--effort".into(), effort.as_str().to_owned()]);
        }
        if turn.read_only.is_some() {
            args.extend(read_only_args(turn, settings));
        }
        args
    }

    fn mcp(&self, set: &McpSet) -> McpArgs {
        super::mcp::claude(&set.launches, set.exclusive)
    }

    /// Its rate limit and task notices; a new turn starts with `init`.
    fn chats(&self) -> bool {
        true
    }

    fn parse(&self, line: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        let Some(message) = serde_json::from_str::<Value>(line).ok() else {
            return Vec::new();
        };
        match message["type"].as_str() {
            Some("system") if message["subtype"] == "init" => {
                let Some(id) = message["session_id"].as_str() else {
                    return Vec::new();
                };
                result.session_id = Some(id.to_owned());
                let mut events = vec![AgentEvent::Session(id.to_owned())];
                events.extend(mcp_failures(&message));
                events
            }
            Some("assistant") => assistant_events(&message),
            Some("user") => user_events(&message),
            Some("rate_limit_event") => {
                result.limit = refused(&message);
                Vec::new()
            }
            Some("result") => vec![finish(&message, result)],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_who_is_signed_in() {
        let env =
            |name: &str| (name == "ANTHROPIC_API_KEY").then(|| "sk-ant-made-up-key-wxyz".into());
        let team = serde_json::json!({
            "loggedIn": true, "authMethod": "claude.ai", "email": "person@example.com",
            "orgId": "org-1", "orgName": "Example Org", "subscriptionType": "team",
        });
        let person = Identity {
            email: Some("person@example.com".into()),
            organization: Some("Example Org".into()),
            plan: Some("team".into()),
            ..Identity::default()
        };
        assert_eq!(identity(&team, &env), person);
        // A key in the environment is used instead of the stored sign-in.
        let mut key = team;
        key["authMethod"] = "api_key".into();
        key["apiKeySource"] = "ANTHROPIC_API_KEY".into();
        let found = identity(&key, &env);
        assert_eq!(found.key_end.as_deref(), Some("wxyz"));
        assert_eq!((found.api_key, found.email), (true, None));
        // A key kept elsewhere is only named.
        key["apiKeySource"] = "apiKeyHelper".into();
        assert!(identity(&key, &env).api_key);
        assert_eq!(identity(&key, &env).key_end, None);
        let vertex = serde_json::json!({"loggedIn": true, "authMethod": "third_party"});
        assert_eq!(identity(&vertex, &env), Identity::default());
    }
    use crate::settings::{DriverKind, ReasoningEffort};

    fn settings() -> AgentSettings {
        AgentSettings {
            driver: DriverKind::Claude,
            command: "claude".into(),
            args: vec!["--permission-mode".into(), "bypassPermissions".into()],
            model: Some("sonnet".into()),
            reasoning_effort: None,
            env: std::collections::BTreeMap::new(),
            login: None,
            login_with_key: None,
            login_status: None,
            setup: Vec::new(),
            instructions: None,
            install: None,
            uninstall: None,
            logout: None,
            endpoint: None,
        }
    }

    /// The result of a turn that printed `lines` and exited with 1.
    fn failed(lines: &[&str]) -> TurnResult {
        let mut result = TurnResult {
            exit: Some(crate::process::Exit::Code(1)),
            ..TurnResult::default()
        };
        for line in lines {
            Claude.parse(line, &mut result);
        }
        result
    }

    #[test]
    fn reads_a_usage_limit_with_its_exact_reset() {
        let text = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s2","result":"You've hit your weekly limit · resets 8:40pm (UTC)"}"#;
        let result = failed(&[text]);
        let limit = result.limited().unwrap();
        assert!(limit.message.starts_with("You've hit your weekly limit"));
        assert!(limit.resets_at.is_some());

        // The event says it to the second.
        let at = chrono::Utc::now().timestamp() + 4_321;
        let event = |status: &str| {
            format!(
                r#"{{"type":"rate_limit_event","rate_limit_info":{{"status":"{status}","resetsAt":{at}}}}}"#
            )
        };
        let result = failed(&[&event("rejected"), text]);
        let resets_at = result.limited().unwrap().resets_at.unwrap();
        assert_eq!(resets_at.timestamp(), at);
        // A warning is about usage that is left.
        let result = failed(&[&event("allowed_warning"), text]);
        let resets_at = result.limited().unwrap().resets_at.unwrap();
        assert_ne!(resets_at.timestamp(), at);
    }

    #[test]
    fn a_turn_that_went_on_or_failed_otherwise_hit_no_limit() {
        let at = chrono::Utc::now().timestamp() + 4_321;
        let event = format!(
            r#"{{"type":"rate_limit_event","rate_limit_info":{{"status":"rejected","resetsAt":{at}}}}}"#
        );
        for result in [
            r#"{"type":"result","is_error":false,"result":"You've hit your limit"}"#,
            r#"{"type":"result","is_error":true,"result":"API Error: 529 overloaded"}"#,
        ] {
            assert_eq!(failed(&[&event, result]).limited(), None, "{result}");
        }
    }

    #[test]
    fn builds_new_and_resumed_turns() {
        let new = Claude.args(
            &Turn {
                prompt: "x",
                session: None,
                mcp: None,
                read_only: None,
            },
            &settings(),
        );
        assert_eq!(
            new[..4],
            ["-p", "--output-format", "stream-json", "--verbose"]
        );
        assert!(!new.contains(&"--resume".to_owned()));
        assert_eq!(new.last().map(String::as_str), Some("bypassPermissions"));
        let resumed = Claude.args(
            &Turn {
                prompt: "x",
                session: Some("abc"),
                mcp: None,
                read_only: None,
            },
            &settings(),
        );
        assert!(resumed.windows(2).any(|w| w == ["--resume", "abc"]));
    }

    #[test]
    fn passes_the_reasoning_effort_as_a_flag() {
        let turn = Turn {
            prompt: "x",
            session: None,
            mcp: None,
            read_only: None,
        };
        // None: no --effort flag.
        assert!(
            !Claude
                .args(&turn, &settings())
                .contains(&"--effort".to_owned())
        );
        // Set: the level rides as `--effort <level>`, verbatim.
        let mut s = settings();
        s.reasoning_effort = Some(ReasoningEffort::Xhigh);
        let args = Claude.args(&turn, &s);
        assert!(
            args.windows(2).any(|w| w == ["--effort", "xhigh"]),
            "{args:?}"
        );
    }

    fn parse_lines(lines: &[&str]) -> (Vec<AgentEvent>, TurnResult) {
        let mut result = TurnResult::default();
        let events = lines
            .iter()
            .flat_map(|l| Claude.parse(l, &mut result))
            .collect();
        (events, result)
    }

    #[test]
    fn parses_the_stream() {
        let (events, result) = parse_lines(&[
            r#"{"type":"system","subtype":"init","session_id":"s1"}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu_1","name":"Bash","input":{"command":"ls -la"}}]}}"#,
            r#"not json"#,
            r#"{"type":"result","is_error":true,"result":"boom","session_id":"s1","total_cost_usd":0.5,"num_turns":3,"duration_api_ms":12345,"usage":{"input_tokens":100,"output_tokens":50,"cache_read_input_tokens":30}}"#,
        ]);
        assert_eq!(events[0], AgentEvent::Session("s1".into()));
        assert_eq!(
            events[1],
            AgentEvent::Tool {
                name: "Bash".into(),
                input: "ls -la".into(),
                id: Some("tu_1".into()),
            }
        );
        assert_eq!(events[2], AgentEvent::Finished);
        assert!(result.is_error);
        assert_eq!(result.cost_usd, Some(0.5));
        assert_eq!(result.input_tokens, Some(100));
        assert_eq!(result.output_tokens, Some(50));
        assert_eq!(result.cache_tokens, Some(30));
        assert_eq!(result.duration_ms, Some(12345));
        assert!(result.session_totals);
    }

    #[test]
    fn reports_a_resumed_sessions_running_totals() {
        // Claude Code 2.1.353: the second call resumes the first one's
        // session and reports the session's totals, not its own.
        let (_, first) = parse_lines(&[
            r#"{"type":"result","is_error":false,"result":"one","session_id":"s1","total_cost_usd":0.02417,"num_turns":1,"duration_api_ms":2821,"usage":{"input_tokens":10,"output_tokens":5}}"#,
        ]);
        let (_, second) = parse_lines(&[
            r#"{"type":"result","is_error":false,"result":"two","session_id":"s1","total_cost_usd":0.02837,"num_turns":1,"duration_api_ms":3670,"usage":{"input_tokens":12,"output_tokens":6}}"#,
        ]);
        assert_eq!(first.cost_usd, Some(0.02417));
        assert_eq!(first.duration_ms, Some(2821));
        assert_eq!(second.cost_usd, Some(0.02837));
        assert_eq!(second.duration_ms, Some(3670));
        assert_eq!(second.turns, Some(1));
        assert_eq!(second.input_tokens, Some(12));
        assert!(first.session_totals && second.session_totals);
    }

    #[test]
    fn reports_mcp_servers_that_did_not_connect() {
        let (events, _) = parse_lines(&[
            r#"{"type":"system","subtype":"init","session_id":"s1","mcp_servers":[{"name":"github","status":"failed"},{"name":"fetch","status":"connected"},{"name":"slow","status":"pending"}]}"#,
        ]);
        assert_eq!(
            events,
            [
                AgentEvent::Session("s1".into()),
                AgentEvent::McpFailed {
                    server: "github".into(),
                    status: "failed".into()
                }
            ]
        );
    }

    #[test]
    fn parses_tool_results() {
        let mut result = TurnResult::default();
        let line = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"file.txt\ndir/"}]}}"#;
        let events = Claude.parse(line, &mut result);
        assert_eq!(
            events,
            vec![AgentEvent::ToolResult {
                output: "file.txt\ndir/".into(),
                id: Some("t1".into()),
            }]
        );
    }

    #[test]
    fn parses_all_tool_results_from_a_user_message() {
        let mut result = TurnResult::default();
        let line = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"one"},{"type":"tool_result","tool_use_id":"t2","content":"two"}]}}"#;
        let events = Claude.parse(line, &mut result);
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            AgentEvent::ToolResult {
                output: "one".into(),
                id: Some("t1".into()),
            }
        );
        assert_eq!(
            events[1],
            AgentEvent::ToolResult {
                output: "two".into(),
                id: Some("t2".into()),
            }
        );
    }

    fn docs_server() -> McpSet {
        McpSet {
            launches: vec![crate::mcp::McpLaunch {
                key: "docs".into(),
                spec: crate::mcp::McpServerSpec::default(),
            }],
            exclusive: false,
            gateway: false,
        }
    }

    /// The runtime's own permissions go, and the operator's instructions,
    /// which `--restricted` leaves out, come back.
    #[test]
    fn a_read_only_turn_can_only_write_its_result() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("CLAUDE.md");
        std::fs::write(&file, "Be kind.").unwrap();
        let mut settings = settings();
        let dir = home.path().display().to_string();
        settings.env.insert("CLAUDE_CONFIG_DIR".into(), dir);
        let set = docs_server();
        let read_only = read_only::ReadOnly::new("/w".as_ref(), "/g".as_ref());
        let mut turn = Turn {
            prompt: "x",
            session: None,
            mcp: Some(&set),
            read_only: Some(&read_only),
        };
        let args = Claude.args(&turn, &settings).join(" ");
        assert!(!args.contains("bypassPermissions"), "{args}");
        assert!(args.contains("--restricted --strict-mcp-config"), "{args}");
        let rights = "--tools Read,Grep,Glob,Write,Edit --permission-mode dontAsk --allowedTools Edit(/.amaru/review.md) Edit(/.amaru/result.json) mcp__docs";
        assert!(args.ends_with(rights), "{args}");
        let given = format!("--append-system-prompt-file {}", file.display());
        assert!(args.contains(&given), "{args}");
        turn.read_only = None;
        let args = Claude.args(&turn, &settings).join(" ");
        assert!(args.contains("bypassPermissions") && !args.contains("--restricted"));
    }
}
