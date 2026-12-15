//! Try a server the way an agent's CLI would: start it (or reach it),
//! shake hands with `initialize`, and ask for its tools.
//!
//! Secret values are filled in from the daemon's environment and the
//! secrets set on the page; they never leave this module: an error is
//! redacted before anyone sees it.

use super::{McpServerSpec, McpTest, McpTransport, expand, redact};
use crate::{
    forge::jira::quoted,
    process::{self, Exit, Spec},
};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, time::Duration, time::Instant};

/// How long a test may take.
pub const TIMEOUT: Duration = Duration::from_secs(20);

const PROTOCOL: &str = "2025-06-18";

fn request(id: u64, method: &str, params: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn initialize() -> Value {
    request(
        1,
        "initialize",
        &json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": { "name": "amaru", "version": env!("CARGO_PKG_VERSION") },
        }),
    )
}

fn initialized() -> Value {
    json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
}

fn tools_list() -> Value {
    request(2, "tools/list", &json!({}))
}

/// The value of a secret: the daemon's own variable, else the page's.
fn lookup(name: &str) -> Option<String> {
    process::env_var(name)
}

/// The spec's values with secrets filled in, and the values used, for
/// redaction. Fails naming the first secret that is not set.
struct Filled {
    command: String,
    args: Vec<String>,
    url: String,
    env: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
    secrets: Vec<String>,
}

fn fill(spec: &McpServerSpec) -> Result<Filled> {
    let missing = spec.missing(&|n| lookup(n).is_some());
    if let Some(name) = missing.first() {
        bail!("the secret {name} is not set: add it on the Secrets page");
    }
    let one = |v: &String| expand(v, &lookup).unwrap_or_default();
    let map = |m: &BTreeMap<String, String>| m.iter().map(|(k, v)| (k.clone(), one(v))).collect();
    let secrets = spec.secrets()?.iter().filter_map(|n| lookup(n)).collect();
    Ok(Filled {
        command: one(&spec.command),
        args: spec.args.iter().map(one).collect(),
        url: one(&spec.url),
        env: map(&spec.env),
        headers: map(&spec.headers),
        secrets,
    })
}

/// Try `spec`, from `cwd` for a local server.
pub async fn test(spec: &McpServerSpec, cwd: &Path) -> McpTest {
    let start = Instant::now();
    let filled = fill(spec);
    let outcome = match &filled {
        Ok(f) if spec.transport == McpTransport::Stdio => stdio(f, cwd).await,
        Ok(f) => http(f).await,
        Err(e) => Err(anyhow::anyhow!("{e:#}")),
    };
    let secrets = filled.map(|f| f.secrets).unwrap_or_default();
    let millis = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let at = chrono::Utc::now().to_rfc3339();
    match outcome {
        Ok(tools) => McpTest {
            ok: true,
            at,
            millis,
            tools,
            error: None,
        },
        Err(e) => McpTest {
            ok: false,
            at,
            millis,
            tools: vec![],
            error: Some(process::tail(&redact(&format!("{e:#}"), &secrets), 1_000)),
        },
    }
}

/// The tools in a `tools/list` answer.
fn tool_names(answer: &Value) -> Result<Vec<String>> {
    if let Some(error) = answer.get("error") {
        bail!(
            "the server refused: {}",
            error["message"].as_str().unwrap_or("no reason")
        );
    }
    let Some(tools) = answer["result"]["tools"].as_array() else {
        bail!("the server's tool list is not valid");
    };
    Ok(tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect())
}

/// The server's process, with the three messages on its stdin.
fn stdio_spec(filled: &Filled, cwd: &Path) -> Spec {
    let input = [initialize(), initialized(), tools_list()]
        .iter()
        .map(|m| format!("{m}\n"))
        .collect::<String>();
    Spec {
        program: filled.command.clone(),
        args: filled.args.clone(),
        env: filled.env.clone(),
        cwd: cwd.to_path_buf(),
        stdin: Some(input),
        timeout: TIMEOUT,
        idle: None,
    }
}

async fn stdio(filled: &Filled, cwd: &Path) -> Result<Vec<String>> {
    let spec = stdio_spec(filled, cwd);
    // A server keeps running after its answers: stop it once it gave them.
    let (stop, cancel) = tokio::sync::watch::channel(false);
    let mut answer = None;
    let output = process::run(&spec, Some(cancel), &mut |line| {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if message["id"] == 2 {
            answer = Some(message);
            // The receiver lives until the run returns.
            let _ = stop.send(true);
        }
    })
    .await?;
    if let Some(answer) = answer {
        return tool_names(&answer);
    }
    let why = match output.exit {
        Exit::TimedOut => format!("no answer within {}s", TIMEOUT.as_secs()),
        Exit::Code(code) => format!("it exited with code {code}"),
        _ => "it stopped".to_owned(),
    };
    bail!(
        "the server did not list its tools: {why}. {}",
        process::tail(output.stderr.trim(), 500)
    )
}

/// The curl config of one JSON-RPC request; headers go through stdin, so
/// no value shows up in the process list.
fn curl_config(filled: &Filled, session: Option<&str>, body: &Value) -> String {
    let mut lines = vec![
        format!("url = {}", quoted(&filled.url)),
        "request = \"POST\"".to_owned(),
        "header = \"Content-Type: application/json\"".to_owned(),
        "header = \"Accept: application/json, text/event-stream\"".to_owned(),
        format!(
            "header = {}",
            quoted(&format!("MCP-Protocol-Version: {PROTOCOL}"))
        ),
        format!("data-binary = {}", quoted(&body.to_string())),
    ];
    if let Some(id) = session {
        lines.push(format!(
            "header = {}",
            quoted(&format!("Mcp-Session-Id: {id}"))
        ));
    }
    for (name, value) in &filled.headers {
        lines.push(format!("header = {}", quoted(&format!("{name}: {value}"))));
    }
    lines.join("\n") + "\n"
}

/// What one HTTP request returned: the session id and the JSON-RPC answer.
struct Reply {
    session: Option<String>,
    status: u16,
    message: Option<Value>,
    text: String,
}

/// Read curl's `--include` output: headers, then a JSON body or an event
/// stream whose `data:` lines hold the answer.
fn reply(raw: &str) -> Reply {
    let (mut head, mut body) = raw.split_once("\n\n").unwrap_or((raw, ""));
    // An interim `100 Continue` comes as a header block of its own.
    while body.starts_with("HTTP/") {
        (head, body) = body.split_once("\n\n").unwrap_or((body, ""));
    }
    let status = head
        .lines()
        .rev()
        .find(|l| l.starts_with("HTTP/"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let session = head.lines().find_map(|l| {
        let (name, value) = l.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("mcp-session-id")
            .then(|| value.trim().to_owned())
    });
    let message = body
        .lines()
        .map(|l| l.strip_prefix("data:").unwrap_or(l).trim())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|m| m.get("id").is_some());
    Reply {
        session,
        status,
        message,
        text: body.trim().to_owned(),
    }
}

async fn post(filled: &Filled, session: Option<&str>, body: &Value) -> Result<Reply> {
    let spec = Spec {
        program: "curl".into(),
        args: ["-sS", "--include", "--config", "-"]
            .map(str::to_owned)
            .to_vec(),
        cwd: std::env::temp_dir(),
        stdin: Some(curl_config(filled, session, body)),
        timeout: TIMEOUT,
        ..Spec::default()
    };
    let mut raw = String::new();
    let output = process::run(&spec, None, &mut |line| {
        raw.push_str(line.trim_end_matches('\r'));
        raw.push('\n');
    })
    .await?;
    if !output.success() {
        bail!("cannot reach the server: {}", output.stderr.trim());
    }
    Ok(reply(&raw))
}

async fn http(filled: &Filled) -> Result<Vec<String>> {
    let first = post(filled, None, &initialize()).await?;
    if !(200..300).contains(&first.status) || first.message.is_none() {
        bail!(
            "the server answered {} to initialize: {}",
            first.status,
            process::tail(&first.text, 300)
        );
    }
    let session = first.session.as_deref();
    // The notification needs no answer; a server that refuses it still
    // shows up in the tool list.
    post(filled, session, &initialized()).await?;
    let list = post(filled, session, &tools_list()).await?;
    match list.message {
        Some(answer) => tool_names(&answer),
        None => bail!(
            "the server answered {} to tools/list: {}",
            list.status,
            process::tail(&list.text, 300)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::reply;

    #[test]
    fn reads_an_event_stream_reply() {
        let raw = "HTTP/2 200\ncontent-type: text/event-stream\nMcp-Session-Id: s-1\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n";
        let r = reply(raw);
        assert_eq!(r.status, 200);
        assert_eq!(r.session.as_deref(), Some("s-1"));
        assert_eq!(r.message.unwrap()["id"], 1);
    }

    #[test]
    fn reads_a_json_reply_after_a_continue() {
        let raw = "HTTP/1.1 100 Continue\n\nHTTP/1.1 401 Unauthorized\n\n{\"error\":\"no\"}\n";
        let r = reply(raw);
        assert_eq!(r.status, 401);
        assert!(r.message.is_none());
        assert_eq!(r.text, "{\"error\":\"no\"}");
    }
}
