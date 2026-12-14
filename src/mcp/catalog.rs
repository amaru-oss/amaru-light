//! Servers Amaru knows how to set up. An entry is added to the store only
//! when an operator picks it, with the secrets it needs.
//!
//! mcpcatalog.dev lists many more, but it has no API: the page links to it,
//! and a server found there is added by pasting its install line.

use super::{McpServerSpec, McpTransport};
use serde::Serialize;
use std::collections::BTreeMap;

/// A secret an entry reads.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct CatalogSecret {
    pub name: &'static str,
    /// Without it the server does not start; an optional one is left out of
    /// the server when it is not set.
    pub required: bool,
    pub help: &'static str,
}

/// One server of the catalog.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct CatalogEntry {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub transport: McpTransport,
    /// The command line or URL, as the page shows it.
    pub address: &'static str,
    pub docs_url: &'static str,
    pub secrets: Vec<CatalogSecret>,
}

fn http(url: &str, headers: &[(&str, &str)]) -> McpServerSpec {
    McpServerSpec {
        transport: McpTransport::Http,
        url: url.to_owned(),
        headers: pairs(headers),
        ..McpServerSpec::default()
    }
}

fn stdio(command: &str, args: &[&str], env: &[(&str, &str)]) -> McpServerSpec {
    McpServerSpec {
        command: command.to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        env: pairs(env),
        ..McpServerSpec::default()
    }
}

fn pairs(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

const CONTEXT7_URL: &str = "https://mcp.context7.com/mcp";
const GITHUB_URL: &str = "https://api.githubcopilot.com/mcp/";

/// The entries, in the order the page shows them.
pub fn entries() -> Vec<CatalogEntry> {
    vec![
        CatalogEntry {
            key: "context7",
            name: "Context7",
            description: "Current documentation and code examples for libraries and frameworks.",
            transport: McpTransport::Http,
            address: CONTEXT7_URL,
            docs_url: "https://github.com/upstash/context7",
            secrets: vec![CatalogSecret {
                name: "CONTEXT7_API_KEY",
                required: false,
                help: "Raises the rate limit; from context7.com/dashboard.",
            }],
        },
        CatalogEntry {
            key: "github",
            name: "GitHub",
            description: "Issues, pull requests, code search and Actions through GitHub's remote server.",
            transport: McpTransport::Http,
            address: GITHUB_URL,
            docs_url: "https://github.com/github/github-mcp-server",
            secrets: vec![CatalogSecret {
                name: "GH_TOKEN",
                required: true,
                help: "A GitHub token with the scopes the agent needs.",
            }],
        },
        CatalogEntry {
            key: "playwright",
            name: "Playwright",
            description: "Drives a browser: open pages, click, fill forms and read what is shown.",
            transport: McpTransport::Stdio,
            address: "npx -y @playwright/mcp@latest",
            docs_url: "https://github.com/microsoft/playwright-mcp",
            secrets: vec![],
        },
        CatalogEntry {
            key: "fetch",
            name: "Fetch",
            description: "Fetches a web page and returns it as Markdown.",
            transport: McpTransport::Stdio,
            address: "uvx mcp-server-fetch",
            docs_url: "https://github.com/modelcontextprotocol/servers/tree/main/src/fetch",
            secrets: vec![],
        },
    ]
}

/// The entry with `key`.
pub fn entry(key: &str) -> Option<CatalogEntry> {
    entries().into_iter().find(|e| e.key == key)
}

/// The server an entry adds. `has` tells which secrets are set: a value
/// that names an optional secret that is not set is left out.
pub fn spec(entry: &CatalogEntry, has: &dyn Fn(&str) -> bool) -> McpServerSpec {
    let mut spec = match entry.key {
        "context7" => http(CONTEXT7_URL, &[("CONTEXT7_API_KEY", "${CONTEXT7_API_KEY}")]),
        "github" => http(GITHUB_URL, &[("Authorization", "Bearer ${GH_TOKEN}")]),
        "playwright" => stdio("npx", &["-y", "@playwright/mcp@latest"], &[]),
        _ => stdio("uvx", &["mcp-server-fetch"], &[]),
    };
    spec.name = entry.name.to_owned();
    spec.description = entry.description.to_owned();
    spec.docs_url = Some(entry.docs_url.to_owned());
    for secret in entry.secrets.iter().filter(|s| !s.required && !has(s.name)) {
        let named = |v: &String| v.contains(&format!("${{{}}}", secret.name));
        spec.headers.retain(|_, v| !named(v));
        spec.env.retain(|_, v| !named(v));
    }
    spec
}

/// Whether `spec` still runs what the catalog entry runs: an operator edits
/// a built-in server's name, variables and headers, not where it is.
pub fn same_address(entry: &CatalogEntry, spec: &McpServerSpec) -> bool {
    let base = self::spec(entry, &|_| true);
    base.transport == spec.transport
        && base.url == spec.url
        && base.command == spec.command
        && base.args == spec.args
}
