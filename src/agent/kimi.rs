//! Kimi Code: `kimi -p --stdin --output-format stream-json`, resumed with
//! `-S <id>`.
//!
//! Print mode asks for no approval, so a turn needs no unattended flags. The
//! stream is one JSON object per line, told apart by its `role`: `assistant`
//! has text (`content`), `tool_calls` or both, `tool` a call's output, and
//! `meta` what the CLI says about itself. The session id comes only at the end
//! of a turn that went well, in the `session.resume_hint`. A failed turn says
//! why on stderr and exits with 1. There is no usage and no cost.

use super::{AgentEvent, Driver, Turn, TurnResult};
use crate::settings::AgentSettings;
use serde_json::Value;

pub struct Kimi;

fn tool_call(call: &Value) -> Option<AgentEvent> {
    let function = &call["function"];
    let input = function["arguments"].as_str().unwrap_or_default();
    Some(AgentEvent::Tool {
        name: function["name"].as_str()?.to_owned(),
        input: if input == "{}" { "" } else { input }.to_owned(),
        id: call["id"].as_str().map(str::to_owned),
    })
}

/// The text of a message, then its tool calls.
fn assistant(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    let calls = message["tool_calls"].as_array().map_or(&[][..], |c| c);
    let text = message["content"].as_str().filter(|t| !t.is_empty());
    // Text before a tool call is not the turn's last message: kept as one, it
    // would hide the reason on stderr when the turn fails after it.
    if calls.is_empty()
        && let Some(text) = text
    {
        text.clone_into(&mut result.text);
    }
    text.map(|t| AgentEvent::Text(t.to_owned()))
        .into_iter()
        .chain(calls.iter().filter_map(tool_call))
        .collect()
}

fn tool_result(message: &Value) -> Option<AgentEvent> {
    let output = message["content"].as_str().filter(|o| !o.is_empty())?;
    Some(AgentEvent::ToolResult {
        output: output.to_owned(),
        id: message["tool_call_id"].as_str().map(str::to_owned),
    })
}

/// Report the session, unless it is the one the turn resumed.
fn session(message: &Value, result: &mut TurnResult) -> Option<AgentEvent> {
    let id = message["session_id"].as_str()?;
    if result.session_id.as_deref() == Some(id) {
        return None;
    }
    result.session_id = Some(id.to_owned());
    Some(AgentEvent::Session(id.to_owned()))
}

fn retry(message: &Value, result: &mut TurnResult) -> AgentEvent {
    let text = message["error_message"]
        .as_str()
        .unwrap_or("the agent is retrying")
        .to_owned();
    result.retry = Some(text.clone());
    AgentEvent::Retry(text)
}

impl Driver for Kimi {
    fn args(&self, turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String> {
        let mut args: Vec<String> = ["-p", "--stdin", "--output-format", "stream-json"]
            .map(String::from)
            .into();
        if let Some(model) = &settings.model {
            args.extend(["-m".into(), model.clone()]);
        }
        if let Some(session) = turn.session {
            args.extend(["-S".into(), session.to_owned()]);
        }
        args.extend(settings.args.iter().cloned());
        args
    }

    fn parse(&self, line: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        let Some(message) = serde_json::from_str::<Value>(line).ok() else {
            return Vec::new();
        };
        match (message["role"].as_str(), message["type"].as_str()) {
            (Some("assistant"), _) => assistant(&message, result),
            (Some("tool"), _) => tool_result(&message).into_iter().collect(),
            (_, Some("session.resume_hint")) => session(&message, result).into_iter().collect(),
            // Not progress: the turn's idle timer keeps running.
            (_, Some("turn.step.retrying")) => vec![retry(&message, result)],
            // Another process has the session open.
            (_, Some("error")) => {
                result.is_error = true;
                if let Some(text) = message["message"].as_str() {
                    text.clone_into(&mut result.text);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agent::Agent, agent::Workplace, process::Exit, settings::DriverKind};
    use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

    #[test]
    fn builds_new_and_resumed_turns() {
        let mut settings = AgentSettings::bare(DriverKind::Kimi, "kimi");
        let new = Turn {
            prompt: "x",
            ..Turn::default()
        };
        let print = ["-p", "--stdin", "--output-format", "stream-json"];
        assert_eq!(Kimi.args(&new, &settings), print);

        settings.model = Some("kimi-code/kimi-for-coding".into());
        settings.args = vec!["--add-dir".into(), "/docs".into()];
        let resumed = Turn {
            session: Some("session_1"),
            ..new
        };
        let more = [
            "-m",
            "kimi-code/kimi-for-coding",
            "-S",
            "session_1",
            "--add-dir",
            "/docs",
        ];
        assert_eq!(
            Kimi.args(&resumed, &settings),
            [&print[..], &more[..]].concat()
        );
    }

    /// What kimi 2.11.1 prints, with a line that a tool let through.
    const STREAM: &str = r#"{"role":"meta","type":"system.version","version":"2.11.1"}
hi
{"role":"assistant","content":"Let me look.","tool_calls":[{"type":"function","id":"c1","function":{"name":"Bash","arguments":"{\"command\":\"echo hi\"}"}},{"type":"function","id":"c2","function":{"name":"TodoList","arguments":"{}"}}]}
{"role":"tool","tool_call_id":"c1","content":"hi\n"}
{"role":"tool","tool_call_id":"c2","content":""}
{"role":"assistant","content":"Done."}
{"role":"meta","type":"session.resume_hint","session_id":"session_1","command":"kimi -r session_1","content":"To resume this session: kimi -r session_1"}"#;

    fn parse(stream: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        stream
            .lines()
            .flat_map(|line| Kimi.parse(line, result))
            .collect()
    }

    #[test]
    fn reports_text_tools_results_and_the_session() {
        let mut result = TurnResult::default();
        let tool = |name: &str, input: &str, id: &str| AgentEvent::Tool {
            name: name.into(),
            input: input.into(),
            id: Some(id.into()),
        };
        assert_eq!(
            parse(STREAM, &mut result),
            [
                AgentEvent::Text("Let me look.".into()),
                tool("Bash", r#"{"command":"echo hi"}"#, "c1"),
                tool("TodoList", "", "c2"),
                AgentEvent::ToolResult {
                    output: "hi\n".into(),
                    id: Some("c1".into()),
                },
                AgentEvent::Text("Done.".into()),
                AgentEvent::Session("session_1".into()),
            ]
        );
        assert_eq!(result.text, "Done.");
        assert_eq!(result.session_id.as_deref(), Some("session_1"));
        assert_eq!((result.cost_usd, result.turns), (None, None));
        assert!(!result.is_error);
    }

    #[test]
    fn a_resumed_session_is_not_reported_again() {
        let mut result = TurnResult {
            session_id: Some("session_1".into()),
            ..TurnResult::default()
        };
        let events = parse(STREAM, &mut result);
        assert!(!events.iter().any(|e| matches!(e, AgentEvent::Session(_))));
        assert_eq!(result.session_id.as_deref(), Some("session_1"));
    }

    #[test]
    fn a_retry_is_not_progress_and_a_busy_session_is_an_error() {
        let mut result = TurnResult::default();
        let line = r#"{"role":"meta","type":"turn.step.retrying","failed_attempt":1,"next_attempt":2,"max_attempts":3,"delay_ms":500,"error_name":"APIConnectionError","error_message":"fetch failed"}"#;
        assert_eq!(
            parse(line, &mut result),
            [AgentEvent::Retry("fetch failed".into())]
        );
        assert_eq!(result.retry.as_deref(), Some("fetch failed"));
        assert!(!result.is_error);

        let line = r#"{"type":"error","code":"session.occupied","message":"The session is open elsewhere."}"#;
        assert!(parse(line, &mut result).is_empty());
        assert!(result.is_error);
        assert_eq!(result.text, "The session is open elsewhere.");
    }

    /// A turn of a CLI that runs `script`.
    async fn run(dir: &Path, script: &str) -> TurnResult {
        let file = dir.join("fake-kimi");
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = AgentSettings::bare(DriverKind::Kimi, &file.display().to_string());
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
        let said = r#"{"role":"assistant","content":"Let me look.","tool_calls":[{"type":"function","id":"c1","function":{"name":"Bash","arguments":"{}"}}]}"#;
        let script = format!(
            "cat >/dev/null\necho '{said}'\necho 'error: failed to run prompt: fetch failed' >&2\nexit 1"
        );
        let result = run(dir.path(), &script).await;
        assert_eq!(result.exit, Some(Exit::Code(1)));
        assert!(!result.succeeded());
        // The ticket shows the text of a failed turn before its stderr.
        assert_eq!(result.text, "");
        assert!(result.stderr.contains("fetch failed"));
        assert_eq!(result.session_id, None);
    }
}
