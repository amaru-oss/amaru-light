//! What the MCP page shows of Wanaku and what a person changes there: the
//! tools, resources and prompts it found behind its forwards, which can be
//! turned on and off, and the forwards added by hand.
//!
//! Wanaku has no route that creates or edits a tool, a resource or a
//! prompt, and a deleted one comes back with the next discovery: turning it
//! off is how to take it from the agents. The forwards of Amaru's own MCP
//! servers follow the store (see the parent module), so they are refused
//! here, except that they can be discovered again.

use super::{Client, Forward, MANAGED_BY, error_of};
use crate::mcp::references;
use amaru_support::http::encode;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Wanaku, or Amaru on its behalf, answered that it will not do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The HTTP status of the answer.
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

fn refused(status: u16, message: impl Into<String>) -> anyhow::Error {
    let message = message.into();
    Refused { status, message }.into()
}

/// What a forward offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Tools,
    Resources,
    Prompts,
}

impl Kind {
    const fn path(self) -> &'static str {
        match self {
            Self::Tools => "/api/v1/tools",
            Self::Resources => "/api/v1/resources",
            Self::Prompts => "/api/v1/prompts",
        }
    }
}

/// A tool, a resource or a prompt. Its texts come from the server behind
/// the forward: the page shows them as plain text, and no prompt has them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    pub namespace: String,
    pub description: String,
    /// Whether agents can see and use it.
    pub enabled: bool,
    /// The forward it came from; `None` for one Wanaku has of its own.
    pub forward: Option<String>,
    /// A resource's address.
    pub uri: Option<String>,
    pub mime_type: Option<String>,
    /// A tool's JSON schema.
    pub input_schema: Option<Value>,
    pub arguments: Vec<Argument>,
}

/// What a prompt asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Argument {
    pub name: String,
    pub description: String,
    pub required: bool,
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The namespace of an entry or a forward that names none.
pub(super) fn namespace(value: &Value) -> String {
    text(&value["namespace"]).unwrap_or_else(|| "default".to_owned())
}

impl Entry {
    fn of(value: &Value) -> Option<Self> {
        Some(Self {
            name: value["name"].as_str()?.to_owned(),
            namespace: namespace(value),
            description: text(&value["description"]).unwrap_or_default(),
            enabled: value["enabled"].as_bool().unwrap_or(true),
            forward: text(&value["forwardId"]),
            uri: text(&value["location"]),
            mime_type: text(&value["mimeType"]),
            input_schema: value.get("inputSchema").filter(|s| !s.is_null()).cloned(),
            arguments: value["arguments"]
                .as_array()
                .map(|all| all.iter().filter_map(Argument::of).collect())
                .unwrap_or_default(),
        })
    }
}

impl Argument {
    fn of(value: &Value) -> Option<Self> {
        Some(Self {
            name: value["name"].as_str()?.to_owned(),
            description: text(&value["description"]).unwrap_or_default(),
            required: value["required"].as_bool().unwrap_or(false),
        })
    }
}

/// Everything the page shows, in every namespace.
#[derive(Clone, Debug, Serialize)]
pub struct Inventory {
    /// The namespace the agents use; they see nothing of the others.
    pub namespace: String,
    /// Every namespace a forward can go in, the agents' first.
    pub namespaces: Vec<String>,
    pub tools: Vec<Entry>,
    pub resources: Vec<Entry>,
    pub prompts: Vec<Entry>,
    pub forwards: Vec<Forward>,
}

/// A forward a person adds or changes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardSpec {
    pub name: String,
    pub address: String,
    pub namespace: String,
}

impl ForwardSpec {
    /// The spec trimmed, or why no forward can have it. Wanaku checks the
    /// address and the namespace itself.
    pub fn clean(self) -> Result<Self> {
        let spec = Self {
            name: self.name.trim().to_owned(),
            address: self.address.trim().to_owned(),
            namespace: self.namespace.trim().to_owned(),
        };
        ensure!(
            references(&spec.address).is_ok_and(|r| r.is_empty()),
            "Wanaku takes no secret in an address: add it as an MCP server instead"
        );
        Ok(spec)
    }

    /// Whether a new forward can have this name. One made outside Amaru may
    /// have another, so changing a forward does not ask.
    pub fn check_name(&self) -> Result<()> {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        ensure!(!self.name.is_empty(), "a forward needs a name");
        // Wanaku does not decode the name in a path, so it could not be
        // changed or removed with every other character in it.
        ensure!(
            self.name.chars().all(plain) && self.name.chars().any(char::is_alphanumeric),
            "a forward's name has only letters, digits, '-', '_' and '.'"
        );
        Ok(())
    }
}

/// `name` in a path as Wanaku compares it: it takes the path as it was sent,
/// without decoding it, so only what cannot stand in a path is encoded.
/// `None` for a name that would lead to another path.
fn raw_segment(name: &str) -> Option<String> {
    if name.split('/').any(|s| matches!(s, "" | "." | "..")) {
        return None;
    }
    let keep = |c: char| c.is_ascii_alphanumeric() || "-._~!$&'()*+,;=:@/".contains(c);
    let part = |c: char| {
        if keep(c) {
            c.to_string()
        } else {
            encode(&c.to_string())
        }
    };
    Some(name.chars().map(part).collect())
}

/// Where Wanaku has the forward `name`, or why it has no such place.
pub(super) fn forward_path(name: &str) -> Result<String> {
    match raw_segment(name) {
        Some(segment) if segment == name && !name.contains('/') => {
            Ok(format!("/api/v1/forwards/{segment}"))
        }
        _ => Err(refused(
            422,
            format!(
                "Wanaku cannot find the forward “{name}” by its name, so it cannot be refreshed, changed or removed"
            ),
        )),
    }
}

impl Client<'_> {
    /// The `data` of a successful answer, or [`Refused`].
    async fn ask(&self, method: &'static str, path: &str, body: Option<&Value>) -> Result<Value> {
        match self.request(method, path, body).await? {
            (200, mut answer) => Ok(answer["data"].take()),
            (status, answer) => Err(refused(status, error_of(&answer))),
        }
    }

    async fn list(&self, path: &'static str) -> Result<Vec<Value>> {
        match self.ask("GET", path, None).await? {
            Value::Array(all) => Ok(all),
            _ => bail!("the answer to {path} has no list: is it Wanaku?"),
        }
    }

    async fn entries(&self, kind: Kind) -> Result<Vec<Entry>> {
        let mut all: Vec<Entry> = self
            .list(kind.path())
            .await?
            .iter()
            .filter_map(Entry::of)
            .collect();
        all.sort_by(|a, b| (&a.name, &a.namespace).cmp(&(&b.name, &b.namespace)));
        Ok(all)
    }

    /// Everything the page shows, from five requests.
    pub async fn inventory(&self) -> Result<Inventory> {
        let (tools, resources, prompts, mut forwards, namespaces) = tokio::try_join!(
            self.entries(Kind::Tools),
            self.entries(Kind::Resources),
            self.entries(Kind::Prompts),
            self.forwards(),
            self.list("/api/v1/namespaces"),
        )?;
        forwards.sort_by(|a, b| a.name.cmp(&b.name));
        let agents = self.settings.namespace.clone();
        // One with members only shows what others hold.
        let concrete = namespaces.iter().filter(|n| n["members"].is_null());
        let mut others: Vec<String> = concrete
            .filter_map(|n| text(&n["name"]))
            .chain(forwards.iter().map(|f| f.namespace.clone()))
            .filter(|n| *n != agents)
            .collect();
        others.sort();
        others.dedup();
        others.insert(0, agents.clone());
        Ok(Inventory {
            namespace: agents,
            namespaces: others,
            tools,
            resources,
            prompts,
            forwards,
        })
    }

    /// Let agents see and use an entry, or not.
    pub async fn set_enabled(
        &self,
        kind: Kind,
        namespace: &str,
        name: &str,
        enabled: bool,
    ) -> Result<Entry> {
        let segment = raw_segment(name);
        let unreachable = || {
            refused(
                422,
                format!(
                    "Wanaku cannot find “{name}” by its name, so it cannot be turned on or off"
                ),
            )
        };
        let state = if enabled { "enable" } else { "disable" };
        let path = format!(
            "{}/{}/{state}?namespace={}",
            kind.path(),
            segment.as_deref().ok_or_else(unreachable)?,
            encode(namespace)
        );
        let answer = self.ask("PUT", &path, None).await;
        // Not found because it was encoded, not because it is gone.
        let missing =
            |e: &anyhow::Error| e.downcast_ref::<Refused>().is_some_and(|r| r.status == 404);
        if segment.as_deref() != Some(name) && answer.as_ref().is_err_and(missing) {
            return Err(unreachable());
        }
        Entry::of(&answer?).context("Wanaku's answer has no entry")
    }

    /// The forward `name` as Wanaku has it, unless it is Amaru's own.
    async fn hand_made(&self, name: &str) -> Result<Value> {
        let forward = self
            .forward_value(name)
            .await?
            .ok_or_else(|| refused(404, format!("no forward {name}")))?;
        if forward["labels"][MANAGED_BY.0] == MANAGED_BY.1 {
            return Err(refused(
                409,
                format!("the forward {name} comes from an MCP server: change that server instead"),
            ));
        }
        Ok(forward)
    }

    /// Register a forward. One whose server does not answer is added too,
    /// not available, and Wanaku keeps trying it.
    pub async fn add_forward(&self, spec: &ForwardSpec) -> Result<Forward> {
        let body = json!({
            "name": spec.name,
            "address": spec.address,
            "namespace": spec.namespace,
        });
        let answer = self.ask("POST", "/api/v1/forwards", Some(&body)).await?;
        Forward::of(&answer["forward"]).context("Wanaku's answer has no forward")
    }

    /// Give a hand-made forward another address or namespace, with the
    /// labels and credentials it has. When its server does not answer,
    /// Wanaku refuses and the forward stays as it was.
    pub async fn change_forward(&self, spec: &ForwardSpec) -> Result<Forward> {
        let mut body = json!({
            "name": spec.name,
            "address": spec.address,
            "namespace": spec.namespace,
        });
        let current = self.hand_made(&spec.name).await?;
        for kept in ["labels", "credentialBindings"] {
            if let Some(value) = current.get(kept) {
                body[kept] = value.clone();
            }
        }
        let answer = self
            .ask("POST", "/api/v1/forwards?replace=true", Some(&body))
            .await?;
        Forward::of(&answer["forward"]).context("Wanaku's answer has no forward")
    }

    /// Remove a hand-made forward, and what Wanaku found behind it.
    pub async fn remove_forward(&self, name: &str) -> Result<()> {
        self.hand_made(name).await?;
        self.ask("DELETE", &forward_path(name)?, None)
            .await
            .map(drop)
    }

    /// Look again at what a forward offers. What was turned off stays off,
    /// and a server that does not answer keeps its entries, not available.
    pub async fn refresh(&self, name: &str) -> Result<Forward> {
        let path = format!("{}/refreshes", forward_path(name)?);
        self.ask("POST", &path, None).await?;
        self.forward(name)
            .await?
            .ok_or_else(|| refused(404, format!("no forward {name}")))
    }
}

#[cfg(test)]
mod tests;
