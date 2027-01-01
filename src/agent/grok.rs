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

use super::cli::{Lookup, text};
use super::{AgentEvent, Driver, Identity, IdentitySource, Turn, TurnResult};
use crate::settings::AgentSettings;
use serde_json::Value;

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
            .filter_map(|p| p.as_str().or_else(|| p["text"].as_str()))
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

fn text_chunk(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    let Some(data) = message["data"].as_str().filter(|t| !t.is_empty()) else {
        return Vec::new();
    };
    result.text.push_str(data);
    vec![AgentEvent::Text(data.to_owned())]
}

fn tool_call(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    // Text before a tool call is not the turn's last message.
    result.text.clear();
    let Some(name) = message["toolName"]
        .as_str()
        .or_else(|| message["title"].as_str())
    else {
        return Vec::new();
    };
    vec![AgentEvent::Tool {
        name: name.to_owned(),
        input: tool_input(&message["rawInput"]),
        id: message["toolCallId"].as_str().map(str::to_owned),
    }]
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
    if let Some(error) = message["error"].as_str() {
        result.is_error = true;
        error.clone_into(&mut result.text);
    }
    session(message, result).into_iter().collect()
}

fn failed(message: &Value, result: &mut TurnResult) {
    result.is_error = true;
    if let Some(text) = message["message"].as_str() {
        text.clone_into(&mut result.text);
    }
}

impl Driver for Grok {
    fn args(&self, turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String> {
        let mut args: Vec<String> = ["-p", "--output-format", "streaming-json"]
            .map(String::from)
            .into();
        if let Some(model) = &settings.model {
            args.extend(["-m".into(), model.clone()]);
        }
        if let Some(session) = turn.session {
            args.extend(["-r".into(), session.to_owned()]);
        }
        args.extend(settings.args.iter().cloned());
        // After the runtime's own args, so the profile's effort wins over one
        // a runtime set in `args`.
        if let Some(effort) = settings.reasoning_effort {
            args.extend(["--reasoning-effort".into(), effort.as_str().to_owned()]);
        }
        args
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
            Some("error") => {
                failed(&message, result);
                Vec::new()
            }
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
        let more = [
            "-m",
            "grok-4.6",
            "-r",
            "sess-1",
            "--always-approve",
            "--reasoning-effort",
            "high",
        ];
        assert_eq!(
            Grok.args(&resumed, &settings),
            [&print[..], &more[..]].concat()
        );
    }

    /// What grok 2.0.31 documents for streaming-json, with a line a tool let
    /// through.
    const STREAM: &str = r#"{"type":"thought","data":"Looking."}
hi
{"type":"text","data":"Let me look."}
{"type":"tool_call","toolCallId":"call_1","title":"Read","kind":"read","status":"in_progress","toolName":"read_file","rawInput":{"path":"src/main.rs"},"content":[],"locations":[]}
{"type":"tool_call_update","toolCallId":"call_1","status":"in_progress","content":[],"locations":[]}
{"type":"tool_call_update","toolCallId":"call_1","status":"completed","content":[],"rawOutput":{"lines":42},"locations":[]}
{"type":"text","data":"Done."}
{"type":"usage","messageId":"resp_1","stopReason":"end_turn","usage":{"input_tokens":8,"output_tokens":2}}
{"type":"end","stopReason":"end_turn","sessionId":"sess-1","requestId":"req-1","cwd":"/repo","num_turns":2,"total_cost_usd":0.01,"usage":{"input_tokens":812,"output_tokens":45,"cache_read_input_tokens":10,"cache_creation_input_tokens":2},"duration_ms":1200}"#;

    fn parse(stream: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        stream
            .lines()
            .flat_map(|line| Grok.parse(line, result))
            .collect()
    }

    #[test]
    fn reports_text_tools_results_and_the_session() {
        let mut result = TurnResult::default();
        assert_eq!(
            parse(STREAM, &mut result),
            [
                AgentEvent::Text("Let me look.".into()),
                AgentEvent::Tool {
                    name: "read_file".into(),
                    input: r#"{"path":"src/main.rs"}"#.into(),
                    id: Some("call_1".into()),
                },
                AgentEvent::ToolResult {
                    output: r#"{"lines":42}"#.into(),
                    id: Some("call_1".into()),
                },
                AgentEvent::Text("Done.".into()),
                AgentEvent::Session("sess-1".into()),
            ]
        );
        assert_eq!(result.text, "Done.");
        assert_eq!(result.session_id.as_deref(), Some("sess-1"));
        assert_eq!(result.cost_usd, Some(0.01));
        assert_eq!(result.turns, Some(2));
        assert_eq!(result.input_tokens, Some(812));
        assert_eq!(result.output_tokens, Some(45));
        assert_eq!(result.cache_tokens, Some(12));
        assert_eq!(result.duration_ms, Some(1200));
        assert!(!result.is_error);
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
        let file = dir.join("fake-grok");
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = AgentSettings::bare(DriverKind::Grok, &file.display().to_string());
        let turn = Turn {
            prompt: "do it",
            ..Turn::default()
        };
        let place = Workplace::new(dir, Duration::from_secs(20));
        Agent::new(settings)
            .run(&turn, place, &mut |_| {})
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
