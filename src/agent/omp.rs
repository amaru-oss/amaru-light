//! oh-my-pi: `omp --mode json`, resumed with `--resume <id>`.
//!
//! A non-TTY stdin forces headless mode, so the prompt goes to stdin like
//! the other drivers. The stream is NDJSON on stdout: a first `session`
//! line names the session, then `message_end` carries a message (its
//! `role`, `text` and `toolCall` blocks, `usage` with the `cost`, and
//! `stopReason`), `tool_execution_end` carries a tool's result,
//! `auto_retry_start` a reconnection, and `agent_end` ends the run.
//!
//! A `message_end`'s `role` decides: only an `assistant` message is the
//! model's, folded for its usage, cost and last text and reported one event
//! per block; a `toolResult` message is tool output, reported as a
//! `ToolResult` the turn attaches to the matching tool call's event, not to
//! the stored agent text. Every other role is input to the model, not
//! narration, and is dropped: `user` echoes the prompt back, and omp injects
//! some itself (`custom` reminders, `developer` notes) that must not count as
//! turns or clear an error.

use super::{AgentEvent, Driver, Turn, TurnResult};
use crate::mcp::{McpArgs, McpSet};
use crate::settings::AgentSettings;
use serde_json::Value;

pub struct Omp;

/// Report the session once, on the first line that names it. On a resumed
/// turn the id is already known, so nothing is reported again.
fn session(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    let Some(id) = message["id"].as_str() else {
        return Vec::new();
    };
    if result.session_id.as_deref() == Some(id) {
        return Vec::new();
    }
    result.session_id = Some(id.to_owned());
    vec![AgentEvent::Session(id.to_owned())]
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

/// Add `extra` to an optional running total.
fn add(total: &mut Option<u64>, extra: Option<u64>) {
    if let Some(n) = extra {
        *total = Some(total.unwrap_or(0) + n);
    }
}

/// Fold an assistant message's usage, cost, model and stop reason into the
/// result. A failed model call reports the reason in `errorMessage`; the
/// process also exits non-zero, but the message is what explains it.
///
/// This counts the main session's messages only. omp keeps the spend of a
/// subagent (its `task` tool) apart (`getSubagentTreeSpend` in 19.8.2) and
/// does not emit it as a `message_end`, so a turn that uses subagents is
/// recorded as cheaper than it was. Left out until the stream carries it (see
/// "Not wired yet" in the pull request).
fn fold(body: &Value, result: &mut TurnResult) {
    let usage = &body["usage"];
    // omp nests the cost inside `usage`; older builds put it at the top.
    if let Some(cost) = body["cost"]["total"]
        .as_f64()
        .or_else(|| usage["cost"]["total"].as_f64())
    {
        result.cost_usd = Some(result.cost_usd.unwrap_or(0.0) + cost);
    }
    add(&mut result.input_tokens, usage["input"].as_u64());
    add(&mut result.output_tokens, usage["output"].as_u64());
    add(
        &mut result.cache_tokens,
        match (usage["cacheRead"].as_u64(), usage["cacheWrite"].as_u64()) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
        },
    );
    if let Some(model) = body["model"].as_str() {
        result.model = Some(model.to_owned());
    }
    result.turns = Some(result.turns.unwrap_or(0) + 1);
    // The latest assistant message decides: a failed model call omp then
    // recovers from (error, auto_retry_start, a good message) must not leave
    // the turn failed. On an error the message's text is its `errorMessage`.
    result.is_error = body["stopReason"].as_str() == Some("error");
    if result.is_error
        && let Some(text) = body["errorMessage"].as_str()
    {
        result.text = text.to_owned();
    }
}

/// The event a `text` or `toolCall` block reports, if any.
fn block_event(part: &Value) -> Option<AgentEvent> {
    match part["type"].as_str() {
        Some("text") => part["text"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(|t| AgentEvent::Text(t.to_owned())),
        // omp's toolCall block carries its id as `id`; `tool_execution_end`
        // then reports the result under `toolCallId` with the same value.
        Some("toolCall") => part["name"].as_str().map(|name| AgentEvent::Tool {
            name: name.to_owned(),
            input: tool_input(&part["arguments"]),
            id: part["id"]
                .as_str()
                .or_else(|| part["toolCallId"].as_str())
                .map(str::to_owned),
        }),
        _ => None,
    }
}

/// Route a `message_end` by its `role`. Only an `assistant` message is the
/// model's: fold it and report its blocks. A `toolResult` message carries tool
/// output (file contents, command output), not agent narration, and no usage
/// or cost, so it is reported as tool results and never folded. The others are
/// input to the model and are dropped: `user` echoes the prompt back, and omp
/// injects some itself, such as `custom` reminders, which must not be folded as
/// a turn nor clear an earlier error.
fn message_end(message: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    let body = &message["message"];
    match body["role"].as_str() {
        Some("assistant") => assistant_message(body, result),
        Some("toolResult") => tool_results(body),
        _ => Vec::new(),
    }
}

/// Join the `text` blocks of a `content` array, leaving every other block
/// (an image, say) out, so raw JSON never reaches the timeline.
fn joined_text(content: &Value) -> String {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["type"] == "text")
        .filter_map(|p| p["text"].as_str())
        .collect()
}

/// The tool output a `toolResult` message carries, reported as one
/// `ToolResult`: the turn attaches it to the matching tool call's event
/// (`Job::note`), not to the stored agent text. Its text blocks are joined,
/// so a result of several blocks is not cut down to its last one.
fn tool_results(body: &Value) -> Vec<AgentEvent> {
    let output = joined_text(&body["content"]);
    if output.is_empty() {
        return Vec::new();
    }
    vec![AgentEvent::ToolResult {
        output,
        id: body["toolCallId"].as_str().map(str::to_owned),
    }]
}

/// Fold an assistant message's usage, cost, model and last text into the
/// result, and report each of its text and tool-call blocks.
fn assistant_message(body: &Value, result: &mut TurnResult) -> Vec<AgentEvent> {
    fold(body, result);
    let Some(content) = body["content"].as_array() else {
        return Vec::new();
    };
    // `fold` kept the error message as the text when the call failed; do not
    // overwrite it with a block the model streamed before it failed.
    if !result.is_error {
        let last_text = content
            .iter()
            .rev()
            .find_map(|p| (p["type"] == "text").then(|| p["text"].as_str()).flatten());
        if let Some(text) = last_text {
            result.text = text.to_owned();
        }
    }
    content.iter().filter_map(block_event).collect()
}

fn retry(message: &Value, result: &mut TurnResult) -> AgentEvent {
    // omp's auto_retry_start describes the failure it is retrying in
    // `errorMessage`; older notes used `message`.
    let text = message["errorMessage"]
        .as_str()
        .or_else(|| message["message"].as_str())
        .unwrap_or("the agent is retrying")
        .to_owned();
    result.retry = Some(text.clone());
    AgentEvent::Retry(text)
}

impl Driver for Omp {
    fn args(&self, turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String> {
        let mut args: Vec<String> = ["--mode", "json"].map(String::from).into();
        if let Some(model) = &settings.model {
            args.extend(["--model".into(), model.clone()]);
        }
        if let Some(session) = turn.session {
            args.extend(["--resume".into(), session.to_owned()]);
        }
        // omp finds `.omp/mcp.json` by itself, so every turn carries
        // `--only-mcp`: the turn's server names, or a name no server has when it
        // writes none. Without it a turn with no profile (and Wanaku off) would
        // load a file left on disk — a repository's own, or one an interrupted
        // turn left — around Amaru. `mcp` (below) writes the matching file.
        let set = turn.mcp.cloned().unwrap_or_default();
        args.extend(super::mcp::omp(&set.launches).args);
        args.extend(settings.args.iter().cloned());
        args
    }

    fn mcp(&self, set: &McpSet) -> McpArgs {
        // omp restricts itself to the file's servers with `--only-mcp`, so a
        // turn always gets exactly `set.launches` (the profile's, or the
        // Wanaku gateway) and never reaches servers around them.
        super::mcp::omp(&set.launches)
    }

    fn parse(&self, line: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        let Some(message) = serde_json::from_str::<Value>(line).ok() else {
            return Vec::new();
        };
        match message["type"].as_str() {
            Some("session") => session(&message, result),
            Some("message_end") => message_end(&message, result),
            Some("tool_execution_end") => {
                // omp's `result` is an object `{content, details}`; older builds
                // sent a plain string. Take its text blocks only, the same as
                // the `toolResult` message that follows with the same
                // `toolCallId` and overwrites this — so an image-only result's
                // raw JSON never lands in the timeline. Kept, not dropped for
                // that later message, so the output shows as the tool runs.
                let result = &message["result"];
                let output = match result.as_str() {
                    Some(s) => s.to_owned(),
                    None => joined_text(&result["content"]),
                };
                if output.is_empty() {
                    return Vec::new();
                }
                vec![AgentEvent::ToolResult {
                    output,
                    id: message["toolCallId"].as_str().map(str::to_owned),
                }]
            }
            // The CLI is reconnecting to the model. Not progress; Amaru logs
            // it and keeps the turn's idle timer running.
            Some("auto_retry_start") => vec![retry(&message, result)],
            Some("agent_end") => vec![AgentEvent::Finished],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> AgentSettings {
        serde_yaml::from_str(
            "driver: omp\ncommand: omp\nargs: [--verbose]\nmodel: anthropic/claude-opus-4\n",
        )
        .unwrap()
    }

    #[test]
    fn builds_new_and_resumed_turns() {
        let new = Omp.args(
            &Turn {
                prompt: "x",
                session: None,
                mcp: None,
                read_only: None,
            },
            &settings(),
        );
        assert_eq!(new[..2], ["--mode", "json"]);
        assert!(
            new.windows(2)
                .any(|w| w == ["--model", "anthropic/claude-opus-4"])
        );
        assert!(!new.contains(&"--resume".to_owned()));
        assert_eq!(new.last().map(String::as_str), Some("--verbose"));

        let resumed = Omp.args(
            &Turn {
                prompt: "x",
                session: Some("sess-1"),
                mcp: None,
                read_only: None,
            },
            &settings(),
        );
        assert!(resumed.windows(2).any(|w| w == ["--resume", "sess-1"]));
    }

    fn parse_lines(lines: &[&str]) -> (Vec<AgentEvent>, TurnResult) {
        let mut result = TurnResult::default();
        let events = lines
            .iter()
            .flat_map(|l| Omp.parse(l, &mut result))
            .collect();
        (events, result)
    }

    const STREAM: &[&str] = &[
        r#"{"type":"session","id":"sess-1"}"#,
        r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Let me look."},{"type":"toolCall","name":"shell","id":"c1","arguments":{"command":"ls"}}],"usage":{"input":100,"output":20,"cacheRead":10,"cacheWrite":5,"cost":{"total":0.25}},"stopReason":"tool_use","model":"anthropic/claude-opus-4"}}"#,
        r#"{"type":"tool_execution_end","toolCallId":"c1","result":{"content":[{"type":"text","text":"a\nb"}],"details":null},"isError":false}"#,
        r#"{"type":"message_end","message":{"role":"toolResult","toolCallId":"c1","content":[{"type":"text","text":"a\nb"}]}}"#,
        r#"not json"#,
        r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Done."}],"usage":{"input":30,"output":10,"cost":{"total":0.5}},"stopReason":"end_turn"}}"#,
        r#"{"type":"agent_end"}"#,
    ];

    #[test]
    fn reports_each_block_a_tool_result_and_the_finish() {
        let (events, result) = parse_lines(STREAM);
        assert_eq!(
            events,
            [
                AgentEvent::Session("sess-1".into()),
                AgentEvent::Text("Let me look.".into()),
                AgentEvent::Tool {
                    name: "shell".into(),
                    input: r#"{"command":"ls"}"#.into(),
                    id: Some("c1".into()),
                },
                // `tool_execution_end` reports the output as the tool runs; the
                // `toolResult` message that follows reports the same text again
                // (it overwrites by `toolCallId` in the timeline).
                AgentEvent::ToolResult {
                    output: "a\nb".into(),
                    id: Some("c1".into()),
                },
                AgentEvent::ToolResult {
                    output: "a\nb".into(),
                    id: Some("c1".into()),
                },
                AgentEvent::Text("Done.".into()),
                AgentEvent::Finished,
            ]
        );
        assert_eq!(result.session_id.as_deref(), Some("sess-1"));
        assert_eq!(result.text, "Done.");
    }

    #[test]
    fn sums_usage_cost_and_keeps_the_model() {
        let (_, result) = parse_lines(STREAM);
        assert_eq!(result.cost_usd, Some(0.75));
        assert_eq!(result.turns, Some(2));
        assert_eq!(result.input_tokens, Some(130));
        assert_eq!(result.output_tokens, Some(30));
        assert_eq!(result.cache_tokens, Some(15));
        assert_eq!(result.model.as_deref(), Some("anthropic/claude-opus-4"));
        assert!(!result.is_error);
    }

    #[test]
    fn a_tool_result_message_joins_its_blocks_into_one() {
        // A `toolResult` message is tool output: report it as one ToolResult
        // (the turn attaches it to the tool call's event) and never fold its
        // (absent) usage. Several text blocks join, not just the last.
        let mut result = TurnResult::default();
        let line = r#"{"type":"message_end","message":{"role":"toolResult","toolCallId":"c1","content":[{"type":"text","text":"first "},{"type":"text","text":"second"}]}}"#;
        assert_eq!(
            Omp.parse(line, &mut result),
            vec![AgentEvent::ToolResult {
                output: "first second".into(),
                id: Some("c1".into()),
            }]
        );
        // Not folded: no turn counted, no cost, and no text stored.
        assert_eq!(result.turns, None);
        assert_eq!(result.cost_usd, None);
        assert_eq!(result.text, "");
    }

    #[test]
    fn a_tool_result_without_a_call_id_still_reports() {
        let mut result = TurnResult::default();
        let line = r#"{"type":"message_end","message":{"role":"toolResult","content":[{"type":"text","text":"out"}]}}"#;
        assert_eq!(
            Omp.parse(line, &mut result),
            vec![AgentEvent::ToolResult {
                output: "out".into(),
                id: None,
            }]
        );
    }

    #[test]
    fn a_user_message_is_ignored() {
        // A `user` message only echoes the prompt back: no events, no fold.
        let mut result = TurnResult::default();
        let line = r#"{"type":"message_end","message":{"role":"user","content":[{"type":"text","text":"do the task"}],"usage":{"input":9,"output":0}}}"#;
        assert!(Omp.parse(line, &mut result).is_empty());
        assert_eq!(result.turns, None);
        assert_eq!(result.input_tokens, None);
        assert_eq!(result.text, "");
    }

    #[test]
    fn an_injected_message_is_dropped_and_keeps_an_error() {
        // omp injects messages of its own (`custom` reminders, `developer`
        // notes). They are input to the model, not its narration: one after a
        // failure must not count as a turn nor clear the error.
        let mut result = TurnResult::default();
        let fail = r#"{"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"error","errorMessage":"Model unavailable"}}"#;
        Omp.parse(fail, &mut result);
        let custom = r#"{"type":"message_end","message":{"role":"custom","content":[{"type":"text","text":"remember to run the tests"}]}}"#;
        assert!(Omp.parse(custom, &mut result).is_empty());
        assert!(result.is_error);
        assert_eq!(result.turns, Some(1));
        assert_eq!(result.text, "Model unavailable");
    }

    #[test]
    fn a_tool_result_of_only_an_image_leaves_no_raw_json() {
        // An object result whose blocks are not text (an image) reports nothing,
        // so its raw JSON never lands in the timeline; the `toolResult` message
        // that follows carries any text.
        let mut result = TurnResult::default();
        let line = r#"{"type":"tool_execution_end","toolCallId":"c1","result":{"content":[{"type":"image","data":"AAAA"}],"details":null}}"#;
        assert!(Omp.parse(line, &mut result).is_empty());
    }

    #[test]
    fn cost_at_the_top_level_still_folds() {
        // Older omp builds put the cost at the message top level, not in usage.
        let mut result = TurnResult::default();
        let line = r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Hi"}],"usage":{"input":1,"output":1},"cost":{"total":0.3},"stopReason":"end_turn"}}"#;
        Omp.parse(line, &mut result);
        assert_eq!(result.cost_usd, Some(0.3));
    }

    #[test]
    fn an_error_stop_fails_the_turn() {
        let mut result = TurnResult {
            session_id: Some("sess-2".into()),
            ..TurnResult::default()
        };
        let line = r#"{"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"error","errorMessage":"Model unavailable: nope"}}"#;
        assert!(Omp.parse(line, &mut result).is_empty());
        assert!(result.is_error);
        assert_eq!(result.text, "Model unavailable: nope");
        assert_eq!(result.session_id.as_deref(), Some("sess-2"));
    }

    #[test]
    fn a_retry_is_reported_but_not_an_error() {
        let mut result = TurnResult::default();
        let line =
            r#"{"type":"auto_retry_start","attempt":2,"errorMessage":"Reconnecting to the model"}"#;
        assert_eq!(
            Omp.parse(line, &mut result),
            vec![AgentEvent::Retry("Reconnecting to the model".into())]
        );
        assert_eq!(result.retry.as_deref(), Some("Reconnecting to the model"));
        assert!(!result.is_error);
    }

    #[test]
    fn an_error_the_cli_recovers_from_does_not_fail_the_turn() {
        // A failed model call, a retry, then a good message: the turn ends
        // clean, with the good message's text, not the error's.
        let stream = [
            r#"{"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"error","errorMessage":"Overloaded"}}"#,
            r#"{"type":"auto_retry_start","attempt":1,"errorMessage":"Overloaded, retrying"}"#,
            r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Done."}],"usage":{"input":5,"output":2},"stopReason":"end_turn"}}"#,
        ];
        let (_, result) = parse_lines(&stream);
        assert!(!result.is_error);
        assert_eq!(result.text, "Done.");
    }

    #[test]
    fn an_error_after_some_text_keeps_the_error_message() {
        // A model call that streamed text and then failed shows the error, not
        // the partial text, as the turn's reason.
        let mut result = TurnResult::default();
        let line = r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Thinking"}],"stopReason":"error","errorMessage":"Rate limited"}}"#;
        Omp.parse(line, &mut result);
        assert!(result.is_error);
        assert_eq!(result.text, "Rate limited");
    }

    #[test]
    fn resuming_does_not_report_the_session_again() {
        let mut result = TurnResult {
            session_id: Some("sess-3".into()),
            ..TurnResult::default()
        };
        let line = r#"{"type":"session","id":"sess-3"}"#;
        assert!(Omp.parse(line, &mut result).is_empty());
    }
}
