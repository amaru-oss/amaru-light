//! Codex: `codex exec --json`, resumed with `codex exec resume <id>`.

use super::cli::text;
use super::{
    AgentEvent, Cli, Driver, Identity, IdentitySource, Instructions, Refusal, Turn, TurnResult,
    limit,
    read_only::{self, Flag, ReadOnly},
};
use crate::mcp::{McpArgs, McpSet};
use crate::settings::AgentSettings;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct Codex;

pub(super) const CLI: Cli = Cli {
    name: "codex",
    vendor: "OpenAI",
    package: "@openai/codex",
    notice: None,
    login: &["login", "--device-auth"],
    key_login: &["login", "--with-api-key"],
    status: &["login", "status"],
    signed_out: None,
    // `codex login status` names nobody. With the credentials in the
    // system's keyring there is no such file, and nobody is shown.
    identity: Some(IdentitySource::File {
        name: "auth.json",
        read: identity,
    }),
    logout: &["logout"],
    account_variable: "CODEX_HOME",
    instructions: Instructions {
        variable: Some("CODEX_HOME"),
        dir: ".codex",
        file: "AGENTS.md",
    },
    reasoning_effort: true,
    endpoint: false,
    read_only: Some(&[Refusal {
        says: "bwrap:",
        advice: "Codex cannot start its sandbox here. In a container, Docker needs the option `--security-opt seccomp=unconfined`, and Podman on a machine with SELinux may need `--security-opt label=disable`",
    }]),
    cloud: &[],
    driver: || Box::new(Codex),
};

/// Who is signed in, from `auth.json`: the claims of its identity token, or
/// the API key. The token does not name the workspace, so there is no
/// organization.
fn identity(auth: &Value) -> Identity {
    if let Some(key) = text(auth, "/OPENAI_API_KEY").filter(|_| auth["auth_mode"] != "chatgpt") {
        return Identity::key(Some(&key));
    }
    let claims = text(auth, "/tokens/id_token").and_then(|token| claims(&token));
    claims.map_or_else(Identity::default, |claims| Identity {
        email: text(&claims, "/email"),
        plan: text(&claims, "/https:~1~1api.openai.com~1auth/chatgpt_plan_type"),
        ..Identity::default()
    })
}

/// The claims of a JSON Web Token. The signature is not checked, as they are
/// only shown.
fn claims(token: &str) -> Option<Value> {
    let bytes = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The flags of a runtime that would give a read-only turn more rights.
const RIGHTS: &[Flag] = &[
    Flag::Alone("--dangerously-bypass-approvals-and-sandbox"),
    Flag::Alone("--yolo"),
    Flag::Alone("--full-auto"),
    Flag::Alone("--approve-for-me"),
    // The same by another name.
    Flag::Alone("--not-so-yolo"),
    Flag::Alone("--trust"),
    Flag::Alone("--dangerously-bypass-hook-trust"),
    Flag::One("--sandbox"),
    Flag::One("-s"),
    Flag::One("--add-dir"),
];

/// Where the CLI at `program` is installed, which its sandbox has to read: npm
/// puts the native program in a package of its own next to the CLI's.
fn install_dir(program: &Path) -> PathBuf {
    let program = program
        .canonicalize()
        .unwrap_or_else(|_| program.to_path_buf());
    let packages = program.ancestors().find(|dir| dir.ends_with("@openai"));
    packages.unwrap_or(&program).to_path_buf()
}

/// The settings of a read-only turn: a permission profile for Codex's own
/// sandbox. Commands see the system's programs, the worktree and its Git
/// directory, write only in `.amaru/` besides what Amaru put there, and reach
/// no network. `sandbox_mode` is for a Codex too old for profiles, which then
/// writes nowhere. A project that Codex trusts, also since an earlier turn,
/// brings a configuration whose MCP servers run outside the sandbox, so it is
/// not trusted here.
fn read_only_args(turn: &ReadOnly, settings: &AgentSettings) -> Vec<String> {
    let quoted = |path: &Path| Value::String(path.display().to_string()).to_string();
    let mut files = String::from(
        r#"":minimal"="read",":project_roots"={"."="read",".amaru"="write",".amaru/context"="read"}"#,
    );
    let program = crate::install::path(settings).map(|p| install_dir(&p));
    for path in std::iter::once(turn.git_dir.clone()).chain(program) {
        files.push_str(&format!(r#",{}="read""#, quoted(&path)));
    }
    [
        r#"sandbox_mode="read-only""#.to_owned(),
        r#"default_permissions="amaru-review""#.to_owned(),
        format!("permissions.amaru-review.filesystem={{{files}}}"),
        "permissions.amaru-review.network.enabled=false".to_owned(),
        format!(
            r#"projects={{{}={{trust_level="untrusted"}},{}={{trust_level="untrusted"}}}}"#,
            quoted(&turn.worktree),
            quoted(&turn.git_dir)
        ),
        r#"approval_policy="never""#.to_owned(),
        r#"web_search="disabled""#.to_owned(),
    ]
    .into_iter()
    .flat_map(|setting| ["-c".to_owned(), setting])
    .collect()
}

fn is_retry(message: &Value) -> bool {
    message["message"]
        .as_str()
        .is_some_and(|m| m.starts_with("Reconnecting"))
}

fn item_event(item: &Value, result: &mut TurnResult) -> Option<AgentEvent> {
    match item["type"].as_str()? {
        "agent_message" => {
            let text = item["text"].as_str()?.to_owned();
            result.text.clone_from(&text);
            Some(AgentEvent::Text(text))
        }
        "error" => {
            let notice = item["message"].as_str()?.to_owned();
            result.retry = Some(notice.clone());
            Some(AgentEvent::Retry(notice))
        }
        "command_execution" => item["command"].as_str().map(|c| AgentEvent::Tool {
            name: c.to_owned(),
            input: String::new(),
            id: None,
        }),
        _ => None,
    }
}

/// Record a turn's failure, and the usage limit when that was it.
fn failed(message: &Value, result: &mut TurnResult) {
    result.is_error = true;
    // `turn.failed` nests its message; `error` does not.
    let text = message["error"]["message"]
        .as_str()
        .or_else(|| message["message"].as_str());
    if let Some(found) = text.and_then(|t| limit::codex(t, chrono::Utc::now())) {
        result.limit = Some(found);
    }
}

impl Driver for Codex {
    fn args(&self, turn: &Turn<'_>, settings: &AgentSettings) -> Vec<String> {
        let mut args = vec!["exec".to_owned(), "--json".to_owned()];
        if let Some(model) = &settings.model {
            args.extend(["--model".into(), model.clone()]);
        }
        args.extend(super::mcp_args(self, turn));
        args.extend(read_only::own_args(turn, settings, RIGHTS));
        // After the runtime's own args, so a later `-c` overrides one it set.
        // Codex has no effort above `high`, so `xhigh`/`max` map to `high`.
        if let Some(effort) = settings.reasoning_effort {
            args.extend([
                "-c".into(),
                format!("model_reasoning_effort={}", effort.codex()),
            ]);
        }
        if let Some(read_only) = turn.read_only {
            args.extend(read_only_args(read_only, settings));
        }
        if let Some(session) = turn.session {
            args.extend(["resume".into(), session.to_owned()]);
        }
        // Read the prompt from stdin.
        args.push("-".into());
        args
    }

    fn mcp(&self, set: &McpSet) -> McpArgs {
        super::mcp::codex(&set.launches)
    }

    fn parse(&self, line: &str, result: &mut TurnResult) -> Vec<AgentEvent> {
        let Some(message) = serde_json::from_str::<Value>(line).ok() else {
            return Vec::new();
        };
        let Some(kind) = message["type"].as_str() else {
            return Vec::new();
        };
        match kind {
            "thread.started" => {
                let Some(id) = message["thread_id"].as_str() else {
                    return Vec::new();
                };
                result.session_id = Some(id.to_owned());
                vec![AgentEvent::Session(id.to_owned())]
            }
            "item.completed" => item_event(&message["item"], result).into_iter().collect(),
            "turn.completed" => vec![AgentEvent::Finished],
            // Codex reports its reconnects as errors; the turn goes on.
            "error" if is_retry(&message) => {
                let notice = message["message"].as_str().unwrap_or_default().to_owned();
                result.retry = Some(notice.clone());
                vec![AgentEvent::Retry(notice)]
            }
            "turn.failed" | "error" => {
                failed(&message, result);
                vec![AgentEvent::Finished]
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_who_is_signed_in() {
        let payload = r#"{"email":"person@example.com","https://api.openai.com/auth":{"chatgpt_plan_type":"plus"}}"#;
        let token = format!("head.{}.signature", URL_SAFE_NO_PAD.encode(payload));
        let auth = serde_json::json!({
            "auth_mode": "chatgpt",
            "tokens": { "id_token": token, "access_token": "secret" },
        });
        let person = Identity {
            email: Some("person@example.com".into()),
            plan: Some("plus".into()),
            ..Identity::default()
        };
        assert_eq!(identity(&auth), person);
        let key = serde_json::json!({
            "auth_mode": "apikey", "OPENAI_API_KEY": "sk-made-up-key-abcd",
        });
        let found = identity(&key);
        assert_eq!(
            (found.api_key, found.key_end.as_deref()),
            (true, Some("abcd"))
        );
        // Four characters of a short key would tell too much of it.
        let short = identity(&serde_json::json!({"OPENAI_API_KEY": "short-key"}));
        assert_eq!((short.api_key, short.key_end), (true, None));
        for unreadable in ["", "x", "a.%%.c", "a.bm90IGpzb24.c"] {
            let auth = serde_json::json!({"tokens": {"id_token": unreadable}});
            assert_eq!(identity(&auth), Identity::default(), "{unreadable}");
        }
    }

    #[test]
    fn resumes_and_parses() {
        let settings: AgentSettings =
            serde_yaml::from_str("driver: codex\ncommand: codex\n").unwrap();
        let args = Codex.args(
            &Turn {
                prompt: "x",
                session: Some("t1"),
                mcp: None,
                read_only: None,
            },
            &settings,
        );
        assert_eq!(args, ["exec", "--json", "resume", "t1", "-"]);
        let mut result = TurnResult::default();
        for line in [
            r#"{"type":"thread.started","thread_id":"t1"}"#,
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"done"}}"#,
            r#"{"type":"turn.completed","usage":{}}"#,
        ] {
            Codex.parse(line, &mut result);
        }
        assert_eq!(result.session_id.as_deref(), Some("t1"));
        assert_eq!(result.text, "done");
        assert!(!result.is_error);
    }

    #[test]
    fn reads_a_usage_limit() {
        let read = |lines: &[&str]| {
            let mut result = TurnResult {
                exit: Some(crate::process::Exit::Code(1)),
                ..TurnResult::default()
            };
            for line in lines {
                Codex.parse(line, &mut result);
            }
            result.limited().cloned()
        };
        // Codex reports it twice, before and as the end of the turn.
        let limit = read(&[
            r#"{"type":"error","message":"You’ve hit your usage limit. Try again in 2 hours."}"#,
            r#"{"type":"turn.failed","error":{"message":"You’ve hit your usage limit. Try again in 2 hours."}}"#,
        ]);
        assert!(limit.unwrap().resets_at.is_some());
        let other = r#"{"type":"turn.failed","error":{"message":"stream disconnected"}}"#;
        assert_eq!(read(&[other]), None);
    }

    #[test]
    fn passes_the_reasoning_effort_as_a_config_override() {
        use crate::settings::ReasoningEffort;
        let turn = Turn {
            prompt: "x",
            session: None,
            mcp: None,
            read_only: None,
        };
        let base: AgentSettings = serde_yaml::from_str("driver: codex\ncommand: codex\n").unwrap();
        // None: no model_reasoning_effort override.
        assert!(
            !Codex
                .args(&turn, &base)
                .iter()
                .any(|a| a.contains("model_reasoning_effort"))
        );
        // Medium passes through; xhigh/max cap to high (Codex has no higher).
        let mut s = base.clone();
        s.reasoning_effort = Some(ReasoningEffort::Medium);
        assert!(
            Codex
                .args(&turn, &s)
                .windows(2)
                .any(|w| w == ["-c", "model_reasoning_effort=medium"])
        );
        s.reasoning_effort = Some(ReasoningEffort::Max);
        assert!(
            Codex
                .args(&turn, &s)
                .windows(2)
                .any(|w| w == ["-c", "model_reasoning_effort=high"])
        );
    }

    #[test]
    fn a_reconnect_is_a_retry_not_a_failure() {
        let mut result = TurnResult::default();
        let notice = r#"{"type":"error","message":"Reconnecting... waiting for network (Connection failed)"}"#;
        assert_eq!(
            Codex.parse(notice, &mut result),
            vec![AgentEvent::Retry(
                "Reconnecting... waiting for network (Connection failed)".into()
            )]
        );
        let fallback = r#"{"type":"item.completed","item":{"type":"error","message":"Falling back to HTTPS"}}"#;
        assert!(matches!(
            Codex.parse(fallback, &mut result).as_slice(),
            [AgentEvent::Retry(_)]
        ));
        Codex.parse(r#"{"type":"turn.completed","usage":{}}"#, &mut result);
        assert!(!result.is_error);
        assert_eq!(result.retry.as_deref(), Some("Falling back to HTTPS"));
        Codex.parse(
            r#"{"type":"error","message":"quota exceeded"}"#,
            &mut result,
        );
        assert!(result.is_error);
    }

    /// A `codex` command in `dir`, linked to the program npm installed.
    fn installed_by_npm(dir: &Path) -> PathBuf {
        let bin = dir.join("lib/@openai/codex/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("codex.js");
        std::fs::write(&program, "").unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&program, mode).unwrap();
        let link = dir.join("codex");
        std::os::unix::fs::symlink(&program, &link).unwrap();
        link
    }

    #[test]
    fn a_read_only_turn_runs_in_codexs_own_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let read_only = ReadOnly::new("/w".as_ref(), "/g".as_ref());
        let settings: AgentSettings = serde_yaml::from_str(&format!(
            "driver: codex\ncommand: {}\nargs: [--dangerously-bypass-approvals-and-sandbox, --not-so-yolo, --trust, -c, a=1]\n",
            installed_by_npm(&dir).display()
        ))
        .unwrap();
        let turn = Turn {
            prompt: "x",
            session: Some("t1"),
            mcp: None,
            read_only: Some(&read_only),
        };
        let args = Codex.args(&turn, &settings);
        let files = format!(
            r#"permissions.amaru-review.filesystem={{":minimal"="read",":project_roots"={{"."="read",".amaru"="write",".amaru/context"="read"}},"/g"="read","{}"="read"}}"#,
            dir.join("lib/@openai").display()
        );
        let trust = r#"projects={"/w"={trust_level="untrusted"},"/g"={trust_level="untrusted"}}"#;
        let network = "permissions.amaru-review.network.enabled=false";
        for setting in [&files, trust, network] {
            assert!(args.iter().any(|a| a == setting), "{setting}: {args:?}");
        }
        assert_eq!(args[..4], ["exec", "--json", "-c", "a=1"]);
        assert_eq!(args[args.len() - 3..], ["resume", "t1", "-"]);
    }
}
