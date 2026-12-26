//! Try a server the way an agent's CLI would: start it (or reach it),
//! shake hands with `initialize`, and ask for its tools.
//!
//! Secret values are filled in from the daemon's environment and the
//! secrets set on the page; they never leave this module: an error is
//! redacted before anyone sees it.

use super::{McpServerSpec, McpTest, McpTransport, expand, redact};
use crate::process::{self, Exit, Spec};
use amaru_support::http::{Curl, HttpClient, Request, Response};
use anyhow::{Context, Result, bail};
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
        ..Spec::default()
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

/// One JSON-RPC request.
fn http_request(filled: &Filled, session: Option<&str>, body: &Value) -> Request {
    let mut request = Request::new("POST", &filled.url, TIMEOUT)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", PROTOCOL)
        .json(body);
    if let Some(id) = session {
        request = request.header("Mcp-Session-Id", id);
    }
    for (name, value) in &filled.headers {
        request = request.header(name, value);
    }
    request
}

/// What one HTTP request returned: the session id and the JSON-RPC answer.
struct Reply {
    session: Option<String>,
    status: u16,
    message: Option<Value>,
    text: String,
}

/// Read an answer: a JSON body, or an event stream whose `data:` lines hold
/// it.
fn reply(answer: &Response) -> Reply {
    let message = answer
        .body
        .lines()
        .map(|l| l.strip_prefix("data:").unwrap_or(l).trim())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|m| m.get("id").is_some());
    Reply {
        session: answer.header("mcp-session-id").map(str::to_owned),
        status: answer.status,
        message,
        text: answer.body.trim().to_owned(),
    }
}

async fn post(filled: &Filled, session: Option<&str>, body: &Value) -> Result<Reply> {
    let request = http_request(filled, session, body);
    let answer = Curl
        .send(&request)
        .await
        .context("cannot reach the server")?;
    Ok(reply(&answer))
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
    use super::*;

    fn answer(status: u16, body: &str) -> Response {
        Response {
            status,
            headers: vec![("Mcp-Session-Id".into(), "s-1".into())],
            body: body.into(),
        }
    }

    #[test]
    fn reads_an_event_stream_reply() {
        let body = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n";
        let r = reply(&answer(200, body));
        assert_eq!(r.status, 200);
        assert_eq!(r.session.as_deref(), Some("s-1"));
        assert_eq!(r.message.unwrap()["id"], 1);
    }

    #[test]
    fn keeps_the_text_of_an_answer_without_a_message() {
        let r = reply(&answer(401, "{\"error\":\"no\"}\n"));
        assert_eq!(r.status, 401);
        assert!(r.message.is_none());
        assert_eq!(r.text, "{\"error\":\"no\"}");
    }
}
