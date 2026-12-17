//! Wanaku (<https://github.com/wanaku-ai/wanaku>), the MCP gateway the
//! container runs next to the daemon.
//!
//! While it is on, every enabled HTTP MCP server in the store is a Wanaku
//! *forward*, in one namespace, and every turn gets a single MCP entry, the
//! namespace's endpoint, in place of the servers' own addresses. Wanaku
//! passes each call on to the server and records it in its audit log.
//!
//! The forwards follow the store: a server is registered when it is created,
//! changed or enabled, and removed when it is disabled or deleted; at the
//! start, [`reconcile`] puts all of them in step. Each forward Amaru makes is
//! labelled `managed-by=amaru`, and Amaru removes only forwards with that
//! label, so forwards an operator added by hand are left alone.
//!
//! Wanaku cannot start a stdio server, so none reaches an agent while it is
//! on. The management API is reached with `curl`, as the MCP probe does.
//!
//! Credentials stay in Amaru: a forward's tool calls pass on the headers
//! the agent sends to the gateway (the `wanaku.forward_headers` label), and
//! the agent sends the headers it would send the server, with the same
//! `${NAME}` references. Wanaku's own discovery request sends no header, so
//! a server that needs one to list its tools shows `available: false`.

use crate::{
    db::Store,
    forge::jira::quoted,
    mcp::{McpServer, McpServerSpec, McpTransport, references},
    process::{self, Spec},
    scheduler::log,
    settings::WanakuSettings,
};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

/// The label on every forward Amaru registers.
pub const MANAGED_BY: (&str, &str) = ("managed-by", "amaru");
/// The forward label that names the headers its calls pass on.
pub const FORWARD_HEADERS: &str = "wanaku.forward_headers";
/// The key of the gateway entry in a CLI's MCP configuration.
pub const GATEWAY_KEY: &str = "wanaku";

/// How long one management call may take: registering a forward runs the
/// server's discovery.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Why `spec` cannot be a Wanaku forward, if it cannot.
pub fn unsupported(spec: &McpServerSpec) -> Option<&'static str> {
    if spec.transport == McpTransport::Stdio {
        return Some(
            "Wanaku forwards only HTTP servers: a stdio server reaches no agent while Wanaku is on",
        );
    }
    if !references(&spec.url).is_ok_and(|r| r.is_empty()) {
        return Some("Wanaku takes no secret in a server's URL");
    }
    None
}

/// The body of `POST /api/v1/forwards` for the server `id`.
pub fn forward_body(id: &str, spec: &McpServerSpec, namespace: &str) -> Value {
    let mut labels = serde_json::Map::new();
    labels.insert(MANAGED_BY.0.into(), MANAGED_BY.1.into());
    if !spec.headers.is_empty() {
        let names: Vec<&str> = spec.headers.keys().map(String::as_str).collect();
        labels.insert(FORWARD_HEADERS.into(), names.join(",").into());
    }
    json!({
        "name": id,
        "address": spec.url,
        "namespace": namespace,
        "labels": labels,
    })
}

/// A forward as Wanaku reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Forward {
    pub name: String,
    pub available: bool,
    /// Why discovery failed, or which tools were skipped for their names.
    pub status: Option<String>,
    /// Amaru registered it.
    #[serde(skip)]
    pub managed: bool,
}

impl Forward {
    fn of(value: &Value) -> Option<Self> {
        Some(Self {
            name: value["name"].as_str()?.to_owned(),
            available: value["available"].as_bool().unwrap_or(true),
            status: value["statusMessage"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            managed: value["labels"][MANAGED_BY.0] == MANAGED_BY.1,
        })
    }
}

/// `text` as one URL path segment or query value.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The management API of one Wanaku.
#[derive(Clone, Copy, Debug)]
pub struct Client<'a> {
    settings: &'a WanakuSettings,
}

/// The status and JSON body of one answer.
type Reply = (u16, Value);

/// The curl config of one request: the body goes through stdin with it.
fn curl_config(url: &str, method: &str, body: Option<&Value>) -> String {
    let mut lines = vec![
        format!("url = {}", quoted(url)),
        format!("request = {}", quoted(method)),
        "silent".to_owned(),
        "show-error".to_owned(),
        // Wanaku is local: a down one fails at once, rather than after the
        // whole timeout, which is left for a forward's discovery.
        "connect-timeout = 3".to_owned(),
        "write-out = \"\\n%{http_code}\"".to_owned(),
    ];
    if let Some(body) = body {
        lines.push("header = \"Content-Type: application/json\"".to_owned());
        lines.push(format!("data-binary = {}", quoted(&body.to_string())));
    }
    lines.join("\n") + "\n"
}

/// Read curl's output: the body, then the status on the last line.
fn parse_reply(raw: &str) -> Result<Reply> {
    let raw = raw.trim_end();
    let (body, status) = raw.rsplit_once('\n').unwrap_or(("", raw));
    let status: u16 = status
        .trim()
        .parse()
        .with_context(|| format!("no HTTP status in {:?}", process::tail(raw, 200)))?;
    let body = serde_json::from_str(body.trim()).unwrap_or(Value::Null);
    Ok((status, body))
}

/// The error an answer gives, for a message.
fn error_of(body: &Value) -> String {
    body["error"]
        .as_str()
        .map_or_else(|| process::tail(&body.to_string(), 300), str::to_owned)
}

impl<'a> Client<'a> {
    pub const fn new(settings: &'a WanakuSettings) -> Self {
        Self { settings }
    }

    async fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Reply> {
        let url = format!("{}{path}", self.settings.api_url.trim_end_matches('/'));
        let spec = Spec {
            program: "curl".into(),
            args: ["--config", "-"].map(str::to_owned).to_vec(),
            cwd: std::env::temp_dir(),
            stdin: Some(curl_config(&url, method, body)),
            timeout: TIMEOUT,
            ..Spec::default()
        };
        let mut raw = String::new();
        let output = process::run(&spec, None, &mut |line| {
            raw.push_str(line);
            raw.push('\n');
        })
        .await?;
        if !output.success() {
            bail!(
                "cannot reach Wanaku at {}: {}",
                self.settings.api_url,
                output.stderr.trim()
            );
        }
        parse_reply(&raw)
    }

    /// Every forward, in every namespace.
    pub async fn forwards(&self) -> Result<Vec<Forward>> {
        let (status, body) = self.request("GET", "/api/v1/forwards", None).await?;
        if status != 200 {
            bail!(
                "Wanaku answered {status} to the forward list: {}",
                error_of(&body)
            );
        }
        Ok(body["data"]
            .as_array()
            .map(|all| all.iter().filter_map(Forward::of).collect())
            .unwrap_or_default())
    }

    async fn forward(&self, name: &str) -> Result<Option<Forward>> {
        let path = format!("/api/v1/forwards/{}", encode(name));
        match self.request("GET", &path, None).await? {
            (200, body) => Ok(Forward::of(&body["data"])),
            (404, _) => Ok(None),
            (status, body) => bail!(
                "Wanaku answered {status} for forward {name}: {}",
                error_of(&body)
            ),
        }
    }

    /// Register the server `id` as a forward, or replace its forward. A
    /// forward of the same name that Amaru did not register is refused.
    pub async fn put(&self, id: &str, spec: &McpServerSpec) -> Result<Forward> {
        if self.forward(id).await?.is_some_and(|f| !f.managed) {
            bail!(
                "Wanaku has a forward named {id} that Amaru did not register; remove or rename it"
            );
        }
        let body = forward_body(id, spec, &self.settings.namespace);
        let (status, reply) = self
            .request("POST", "/api/v1/forwards?replace=true", Some(&body))
            .await?;
        let (status, reply) = if status == 502 {
            log(&format!(
                "wanaku: replacing forward {id} failed (502: {}); registering it again",
                error_of(&reply)
            ));
            // A replacement whose discovery fails changes nothing: put the
            // new address in place anyway, so that the forward follows the
            // store and reports why it is not available.
            self.remove(id).await?;
            self.request("POST", "/api/v1/forwards", Some(&body))
                .await?
        } else {
            (status, reply)
        };
        if status != 200 {
            bail!(
                "Wanaku answered {status} to forward {id}: {}",
                error_of(&reply)
            );
        }
        Forward::of(&reply["data"]["forward"])
            .with_context(|| format!("Wanaku's answer for forward {id} has no forward"))
    }

    /// Remove the forward `id` if Amaru registered it.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let path = format!(
            "/api/v1/forwards/{}?label.{}={}",
            encode(id),
            encode(MANAGED_BY.0),
            encode(MANAGED_BY.1)
        );
        match self.request("DELETE", &path, None).await? {
            // 404: none; 409: someone else's, which stays.
            (200 | 404 | 409, _) => Ok(()),
            (status, body) => bail!(
                "Wanaku answered {status} to removing forward {id}: {}",
                error_of(&body)
            ),
        }
    }
}

/// Whether `server` should be a forward.
fn wanted(server: &McpServer) -> bool {
    server.spec.enabled && unsupported(&server.spec).is_none()
}

/// Put the forward of the server `id` in step with the store: registered
/// while the server is enabled and Wanaku can forward it, else removed.
pub async fn sync(settings: &WanakuSettings, store: &Store, id: &str) -> Result<()> {
    let client = Client::new(settings);
    match store.mcp_server(id)? {
        Some(server) if wanted(&server) => client.put(id, &server.spec).await.map(drop),
        _ => client.remove(id).await,
    }
}

/// Put every forward in step with the store: register each server that
/// should be one, and remove Amaru's forwards of the servers that should
/// not. Each failure is collected, so that one bad server stops no other.
pub async fn reconcile(settings: &WanakuSettings, store: &Store) -> Result<Vec<String>> {
    let client = Client::new(settings);
    // The forwards first: one a server change registers meanwhile is not
    // in this list, so it is not taken for a leftover.
    let existing = client.forwards().await?;
    let servers = store.mcp_servers()?;
    let mut failures = Vec::new();
    for forward in existing.iter().filter(|f| f.managed) {
        let stale = !servers.iter().any(|s| s.id == forward.name && wanted(s));
        if stale && let Err(e) = client.remove(&forward.name).await {
            failures.push(format!("{}: {e:#}", forward.name));
        }
    }
    for server in servers.iter().filter(|s| wanted(s)) {
        if let Err(e) = client.put(&server.id, &server.spec).await {
            failures.push(format!("{}: {e:#}", server.id));
        }
    }
    Ok(failures)
}

/// Reconcile when the daemon starts, trying again while Wanaku does not
/// answer yet; each failure is logged, and no turn waits for this.
pub async fn reconcile_at_start(settings: WanakuSettings, store: std::sync::Arc<Store>) {
    for attempt in 1..=6u32 {
        match reconcile(&settings, &store).await {
            Ok(failures) => {
                for failure in &failures {
                    log(&format!("wanaku: forward {failure}"));
                }
                log(&format!(
                    "wanaku: forwards in step with the MCP servers ({} failed)",
                    failures.len()
                ));
                return;
            }
            Err(e) => {
                log(&format!(
                    "wanaku: cannot put the forwards in step (attempt {attempt} of 6): {e:#}"
                ));
                tokio::time::sleep(Duration::from_secs(5 * u64::from(attempt))).await;
            }
        }
    }
}

/// Each of Amaru's forwards by name, for the server pages.
pub async fn statuses(settings: &WanakuSettings) -> Result<BTreeMap<String, Forward>> {
    Ok(Client::new(settings)
        .forwards()
        .await?
        .into_iter()
        .filter(|f| f.managed)
        .map(|f| (f.name.clone(), f))
        .collect())
}

#[cfg(test)]
mod tests;
