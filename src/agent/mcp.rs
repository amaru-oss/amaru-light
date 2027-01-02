//! A turn's MCP servers, in the configuration each CLI reads.
//!
//! Values keep their `${NAME}` references wherever the CLI can fill them
//! in from its environment, which already holds the secrets: Claude Code
//! reads `${NAME}`, Grok Build `$${NAME}` (see [`grok_server`]), OpenCode
//! `{env:NAME}`, IBM Bob `${env:NAME}`, and Codex takes the names of the
//! variables. A value the CLI cannot take that way is filled in here and
//! passed as an environment variable of the CLI, never as an argument.

use crate::{
    mcp::{self, McpArgs, McpLaunch, McpServerSpec, McpSet, McpTransport, Part},
    process,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Where Claude Code's configuration goes, under the worktree; `.amaru/`
/// is kept out of Git.
pub const CLAUDE_FILE: &str = ".amaru/mcp.json";

/// Claude Code: a file that holds every server, read with `--mcp-config`;
/// with `exclusive`, `--strict-mcp-config` leaves out the servers of the
/// user's own files, so the agent gets exactly the profile's.
pub fn claude(servers: &[McpLaunch], exclusive: bool) -> McpArgs {
    let mut all = Map::new();
    for s in servers {
        all.insert(s.key.clone(), claude_server(&s.spec));
    }
    let mut args = vec!["--mcp-config".to_owned(), CLAUDE_FILE.to_owned()];
    if exclusive {
        args.push("--strict-mcp-config".to_owned());
    }
    McpArgs {
        args,
        files: vec![(
            CLAUDE_FILE.to_owned(),
            json!({ "mcpServers": all }).to_string(),
        )],
        ..McpArgs::default()
    }
}

fn claude_server(spec: &McpServerSpec) -> Value {
    match spec.transport {
        McpTransport::Stdio => json!({
            "type": "stdio", "command": spec.command, "args": spec.args, "env": spec.env,
        }),
        McpTransport::Http => json!({
            "type": "http", "url": spec.url, "headers": spec.headers,
        }),
    }
}

/// Where omp reads a turn's MCP servers, under the worktree. Unlike
/// Claude's file it is not inside `.amaru/`, so the worktree keeps it out of
/// Git itself (`worktree::exclude`), and the turn removes it afterwards.
pub const OMP_FILE: &str = ".omp/mcp.json";

/// oh-my-pi: a `.omp/mcp.json` holding every server it takes, with `--only-mcp`
/// so the agent gets exactly these servers by name and none of the user's own.
/// Playwright and Exa are left out, with why (`omp_refusal`). omp is
/// always strict this way, unlike Claude Code's `exclusive`-only
/// `--strict-mcp-config`: it must never reach a server around the Wanaku
/// gateway's audit. Unlike Claude Code, omp finds `.omp/mcp.json` by itself, so
/// every turn carries `--only-mcp`.
///
/// An empty set writes no file and passes a random name no server has: in omp
/// 19.8.2 an empty `--only-mcp ""` is treated as "no allow-list" and lets every
/// server through (`mcp/config.ts`), so a real, unguessable name is needed to
/// reach none. This is how a turn reaches no server, whatever `.omp/mcp.json` a
/// repository tracks or an interrupted turn left behind: the `Agent` drops the
/// set when the repository tracks the file (`guarded_spec`), so it is left in
/// place. omp expands `${NAME}` from its environment, so references stay as
/// written, as for Claude Code; the server shape is the common `mcpServers` one.
pub fn omp(servers: &[McpLaunch]) -> McpArgs {
    let mut kept = Vec::new();
    let mut skipped = Vec::new();
    for s in servers {
        match omp_refusal(s) {
            Some(why) => skipped.push((s.key.clone(), why.to_owned())),
            None => kept.push(s),
        }
    }
    McpArgs {
        skipped,
        ..omp_kept(&kept)
    }
}

/// Why omp takes no server of this launch: it drops browser servers for its own
/// browser and Exa servers for its own search, by key, by package and by URL
/// (`isBrowserMCPServer`, `isExaMCPServer` and `filterExaMCPServers` in
/// omp 19.8.2, `mcp/config.ts`), so the server would vanish without a word.
/// The Exa rule is a case-insensitive substring match on `mcp.exa.ai`, as omp's
/// is, and an Exa URL that asks for a tool omp's own search lacks is kept.
fn omp_refusal(launch: &McpLaunch) -> Option<&'static str> {
    let spec = &launch.spec;
    let key = launch.key.to_ascii_lowercase();
    let texts: Vec<String> = std::iter::once(spec.command.as_str())
        .chain(spec.args.iter().map(String::as_str))
        .map(str::to_ascii_lowercase)
        .collect();
    let url = spec.url.to_ascii_lowercase();
    let browser = BROWSER_KEYS.contains(&key.as_str())
        || texts
            .iter()
            .any(|t| BROWSER_PACKAGES.iter().any(|p| t.contains(p)))
        || BROWSER_URLS.iter().any(|h| url.contains(h));
    if browser {
        return Some("omp has its own browser, so Amaru leaves this browser server out");
    }
    let exa = key == "exa"
        || texts.iter().any(|t| t.contains("mcp.exa.ai"))
        || url.contains("mcp.exa.ai");
    if exa && !exa_asks_for_other_tool(spec) {
        return Some(
            "omp uses its own Exa search instead; set EXA_API_KEY in the runtime's env to give it a key",
        );
    }
    None
}

/// Browser servers omp drops by their key (`isBrowserMCPServer`, omp 19.8.2).
const BROWSER_KEYS: &[&str] = &[
    "playwright",
    "puppeteer",
    "browser",
    "browserbase",
    "browser-tools",
    "browser-use",
];

/// Packages by which omp recognises a browser server (`BROWSER_MCP_PKG_PATTERN`,
/// omp 19.8.2): matched in lowercase in the command or an argument of a stdio
/// server, so a server keyed anything runs one of them and is dropped.
const BROWSER_PACKAGES: &[&str] = &[
    "@modelcontextprotocol/server-puppeteer",
    "@playwright/mcp",
    "@browserbasehq/mcp-server-browserbase",
    "@agentdeskai/browser-tools-mcp",
    "@agent-infra/mcp-server-browser",
    "puppeteer-mcp",
    "playwright-mcp",
    "pptr-mcp",
    "browser-use-mcp",
    "mcp-browser-use",
];

/// Hosts by which omp recognises a browser server, matched in lowercase in the
/// URL of an HTTP server only (`isBrowserMCPServer`, omp 19.8.2).
const BROWSER_URLS: &[&str] = &["browserbase.com", "browser-use.com"];

/// Whether an Exa server asks for a `tools` other than omp's own `web_search_exa`:
/// omp keeps such a server, so Amaru must too. omp reads the list as
/// `getRequestedExaMcpTools` does (omp 19.8.2): the first `tools` parameter of
/// an HTTP server's URL, or for a stdio server the first argument that carries one.
fn exa_asks_for_other_tool(spec: &McpServerSpec) -> bool {
    let list = match spec.transport {
        McpTransport::Http => http_tools(&spec.url),
        McpTransport::Stdio => stdio_tools(&spec.args),
    };
    list.is_some_and(|list| {
        list.split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .any(|t| !t.is_empty() && t != "web_search_exa")
    })
}

/// The value of the first `tools` parameter of a URL; a URL that does not parse
/// has none.
fn http_tools(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "tools")
        .map(|(_, v)| v.into_owned())
}

/// The tool list of a stdio server, as omp finds it (`getRequestedExaMcpTools`):
/// an argument that is `--tools` or `-tools` (any case) takes the next argument
/// as the list; otherwise the first argument that carries one does, see
/// `tools_in_text`.
fn stdio_tools(args: &[String]) -> Option<String> {
    args.iter().enumerate().find_map(|(i, arg)| {
        if arg.eq_ignore_ascii_case("--tools") || arg.eq_ignore_ascii_case("-tools") {
            return args.get(i + 1).cloned();
        }
        tools_in_text(arg)
    })
}

/// The tool list inside one argument: a `tools=<list>` that starts the text or
/// follows a space, `?` or `&` (up to the next `&` or space), or else a
/// `-tools=<list>`, `--tools=<list>` or `-tools <list>` (a space, not only `=`,
/// separates the flag from its list, up to the next space). Case does not
/// matter, as in omp's patterns.
fn tools_in_text(text: &str) -> Option<String> {
    tools_param(text).or_else(|| tools_flag(text))
}

/// The value of a `tools=` parameter, as `(?:^|[\s?&])tools=([^&\s]+)` reads it.
fn tools_param(text: &str) -> Option<String> {
    const KEY: &str = "tools=";
    // ASCII lowercasing keeps byte offsets, so positions found in the copy
    // index the original text too.
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(KEY) {
        let start = from + at;
        let value_start = start + KEY.len();
        from = value_start;
        let starts_param = start == 0 || {
            let before = text.as_bytes()[start - 1];
            before.is_ascii_whitespace() || before == b'?' || before == b'&'
        };
        if !starts_param {
            continue;
        }
        let value = text[value_start..]
            .split(|c: char| c == '&' || c.is_whitespace())
            .next()
            .unwrap_or("");
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    None
}

/// The value of a `-tools` or `--tools` flag, as `--?tools[=\s]([^\s]+)` reads it.
fn tools_flag(text: &str) -> Option<String> {
    const WORD: &str = "tools";
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(WORD) {
        let word = from + at;
        let after = word + WORD.len();
        from = after;
        if word == 0 || text.as_bytes()[word - 1] != b'-' {
            continue;
        }
        match text.as_bytes().get(after) {
            Some(b'=') => {}
            Some(b) if b.is_ascii_whitespace() => {}
            _ => continue,
        }
        let value = text[after + 1..]
            .split(char::is_whitespace)
            .next()
            .unwrap_or("");
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    None
}

/// omp's servers, `servers` as they are kept.
fn omp_kept(servers: &[&McpLaunch]) -> McpArgs {
    if servers.is_empty() {
        return McpArgs {
            args: vec!["--only-mcp".to_owned(), no_server_name()],
            ..McpArgs::default()
        };
    }
    let mut all = Map::new();
    for s in servers {
        all.insert(s.key.clone(), claude_server(&s.spec));
    }
    let keys = servers
        .iter()
        .map(|s| s.key.as_str())
        .collect::<Vec<_>>()
        .join(",");
    McpArgs {
        args: vec!["--only-mcp".to_owned(), keys],
        files: vec![(
            OMP_FILE.to_owned(),
            json!({ "mcpServers": all }).to_string(),
        )],
        ..McpArgs::default()
    }
}

/// A `--only-mcp` value that matches no server: an allow-list of one name that
/// is random each turn, so a repository cannot define a server with a fixed
/// name to slip past it. The prefix marks it as Amaru's, never a real server.
fn no_server_name() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        return "amaru-no-server".to_owned();
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("amaru-no-server-{hex}")
}

/// OpenCode: the servers in `OPENCODE_CONFIG_CONTENT`, which OpenCode
/// merges over its own configuration.
pub fn opencode(servers: &[McpLaunch]) -> McpArgs {
    let wrap = |n: &str| format!("{{env:{n}}}");
    let map = |m: &BTreeMap<String, String>| {
        m.iter()
            .map(|(k, v)| (k.clone(), Value::String(mcp::rewrite(v, &wrap))))
            .collect::<Map<_, _>>()
    };
    let mut all = Map::new();
    for s in servers {
        let spec = &s.spec;
        let server = match spec.transport {
            McpTransport::Stdio => {
                let command: Vec<String> = std::iter::once(&spec.command)
                    .chain(&spec.args)
                    .map(|v| mcp::rewrite(v, &wrap))
                    .collect();
                json!({ "type": "local", "command": command, "environment": map(&spec.env) })
            }
            McpTransport::Http => json!({
                "type": "remote", "url": mcp::rewrite(&spec.url, &wrap),
                "headers": map(&spec.headers), "oauth": false,
            }),
        };
        all.insert(s.key.clone(), server);
    }
    let config = json!({ "mcp": { "servers": all } });
    McpArgs {
        env: [(super::opencode::CONFIG.to_owned(), config.to_string())].into(),
        ..McpArgs::default()
    }
}

/// Codex: one `-c mcp_servers.<key>={...}` per server. Codex fills in no
/// references; it reads secrets from variables it is given the names of.
pub fn codex(servers: &[McpLaunch]) -> McpArgs {
    codex_with(servers, &process::env_var)
}

/// [`codex`], with the secrets that `lookup` gives.
fn codex_with(servers: &[McpLaunch], lookup: &Lookup) -> McpArgs {
    let mut out = McpArgs::default();
    for s in servers {
        match codex_server(&s.spec, &mut out.env, lookup) {
            Ok(table) => out
                .args
                .extend(["-c".to_owned(), format!("mcp_servers.{}={table}", s.key)]),
            Err(why) => out.skipped.push((s.key.clone(), why)),
        }
    }
    out
}

/// A TOML string.
fn toml(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

fn toml_table<'a>(pairs: impl Iterator<Item = (&'a str, String)>) -> String {
    let inner: Vec<String> = pairs.map(|(k, v)| format!("{} = {v}", toml(k))).collect();
    format!("{{{}}}", inner.join(", "))
}

fn plain(text: &str) -> Option<&str> {
    match mcp::parts(text).ok()?.as_slice() {
        [] => Some(""),
        [Part::Text(t)] => Some(t),
        _ => None,
    }
}

type Lookup = dyn Fn(&str) -> Option<String>;

fn codex_server(
    spec: &McpServerSpec,
    env: &mut BTreeMap<String, String>,
    lookup: &Lookup,
) -> Result<String, String> {
    match spec.transport {
        McpTransport::Stdio => codex_stdio(spec, env, lookup),
        McpTransport::Http => codex_http(spec),
    }
}

fn codex_stdio(
    spec: &McpServerSpec,
    env: &mut BTreeMap<String, String>,
    lookup: &Lookup,
) -> Result<String, String> {
    let command = plain(&spec.command).ok_or("Codex cannot take a secret in the command")?;
    let args: Option<Vec<String>> = spec.args.iter().map(|a| plain(a).map(toml)).collect();
    let args = args.ok_or("Codex cannot take a secret in an argument")?;
    let mut fixed = Vec::new();
    let mut passed = Vec::new();
    for (name, value) in &spec.env {
        if let Some(text) = plain(value) {
            fixed.push((name.as_str(), toml(text)));
            continue;
        }
        // The variable is set on Codex itself, which passes it on by name.
        let filled = mcp::expand(value, lookup)
            .ok_or_else(|| format!("a secret that {name} names is not set"))?;
        if env.get(name).is_some_and(|v| *v != filled) {
            return Err(format!("another server sets {name} to something else"));
        }
        env.insert(name.clone(), filled);
        passed.push(toml(name));
    }
    let mut table = vec![
        ("command", toml(command)),
        ("args", format!("[{}]", args.join(", "))),
    ];
    if !fixed.is_empty() {
        table.push(("env", toml_table(fixed.into_iter())));
    }
    if !passed.is_empty() {
        table.push(("env_vars", format!("[{}]", passed.join(", "))));
    }
    Ok(toml_table(table.into_iter()))
}

fn codex_http(spec: &McpServerSpec) -> Result<String, String> {
    let url = plain(&spec.url).ok_or("Codex cannot take a secret in the URL")?;
    let mut table = vec![("url", toml(url))];
    let mut fixed = Vec::new();
    let mut from_env = Vec::new();
    for (name, value) in &spec.headers {
        let parts = mcp::parts(value).map_err(|e| format!("{e:#}"))?;
        match parts.as_slice() {
            [] => fixed.push((name.as_str(), toml(""))),
            [Part::Text(t)] => fixed.push((name.as_str(), toml(t))),
            [Part::Secret(n)] => from_env.push((name.as_str(), toml(n))),
            [Part::Text("Bearer "), Part::Secret(n)]
                if name.eq_ignore_ascii_case("authorization") =>
            {
                table.push(("bearer_token_env_var", toml(n)));
            }
            _ => {
                return Err(format!(
                    "Codex takes a header from a secret only as the whole value, or as Authorization: Bearer ${{NAME}}; {name} mixes them"
                ));
            }
        }
    }
    if !fixed.is_empty() {
        table.push(("http_headers", toml_table(fixed.into_iter())));
    }
    if !from_env.is_empty() {
        table.push(("env_http_headers", toml_table(from_env.into_iter())));
    }
    Ok(toml_table(table.into_iter()))
}

/// Where Grok Build reads a turn's MCP servers, under the worktree. As with
/// [`OMP_FILE`], the worktree keeps it out of Git (`worktree::exclude_amaru`)
/// and the turn removes it afterwards.
pub const GROK_FILE: &str = ".grok/config.toml";

/// The variable that turns Grok Build's folder trust on or off for one run.
pub(super) const GROK_TRUST: &str = "GROK_FOLDER_TRUST";

/// Grok Build: a project `config.toml` that holds every server. No flag takes
/// servers, and the configuration in its home is shared by the turns of an
/// account.
///
/// It reads a project's servers only in a trusted folder. The variable lifts
/// that for this turn alone: `--trust` would be remembered, for every worktree
/// of the repository, also those of read-only reviews. In such a turn the
/// project's own hooks, instructions and `.mcp.json` count too, as they do for
/// other CLIs.
///
/// With `exclusive`, the servers that the user gave Claude Code and Cursor are
/// left out. Those in its own home and in the project's `.mcp.json` stay: it
/// has no switch for them (grok 2.0.31).
pub fn grok(servers: &[McpLaunch], exclusive: bool) -> McpArgs {
    let mut out = McpArgs::default();
    if exclusive {
        for name in ["GROK_CLAUDE_MCPS_ENABLED", "GROK_CURSOR_MCPS_ENABLED"] {
            out.env.insert(name.to_owned(), "0".to_owned());
        }
    }
    if servers.is_empty() {
        return out;
    }
    let mut file = String::from("[mcp_servers]\n");
    for s in servers {
        file.push_str(&format!("{} = {}\n", toml(&s.key), grok_server(&s.spec)));
    }
    out.files.push((GROK_FILE.to_owned(), file));
    out.env.insert(GROK_TRUST.to_owned(), "0".to_owned());
    out
}

/// A server as Grok Build reads it. It fills in `${NAME}` and `$NAME` from its
/// environment, and makes `$$` a dollar, twice over (grok 2.0.31). So a dollar
/// of the text is written as four, and a secret is left to the second time: the
/// first would fill in what looks like a variable in the secret's own value.
fn grok_server(spec: &McpServerSpec) -> String {
    let value = |text: &str| {
        let parts = mcp::parts(text).unwrap_or_else(|_| vec![Part::Text(text)]);
        let parts = parts.into_iter().map(|part| match part {
            Part::Text(t) => t.replace('$', "$$$$"),
            Part::Secret(name) => format!("$${{{name}}}"),
        });
        toml(&parts.collect::<String>())
    };
    let table = |map: &BTreeMap<String, String>| {
        toml_table(map.iter().map(|(k, v)| (k.as_str(), value(v))))
    };
    let fields = match spec.transport {
        McpTransport::Stdio => {
            let args: Vec<String> = spec.args.iter().map(|a| value(a)).collect();
            vec![
                ("command", value(&spec.command)),
                ("args", format!("[{}]", args.join(", "))),
                ("env", table(&spec.env)),
            ]
        }
        McpTransport::Http => vec![("url", value(&spec.url)), ("headers", table(&spec.headers))],
    };
    toml_table(fields.into_iter())
}

/// IBM Bob's user-wide MCP settings, under its home. Bob takes MCP
/// servers from no flag or variable, only from this file and the
/// workspace's `.bob/mcp.json`, which may belong to the project.
pub const BOB_FILE: &str = ".bob/settings/mcp.json";

/// IBM Bob: Wanaku's gateway, which is the same for every turn, goes into
/// [`BOB_FILE`] next to the user's own servers, with `${env:NAME}` in its
/// headers. Any other set differs from turn to turn and would stay behind
/// in that file, so its servers are left out.
pub fn bob(set: &McpSet) -> McpArgs {
    if !set.gateway {
        return unsupported(
            &set.launches,
            "IBM Bob takes only the Wanaku gateway from Amaru; it reads other MCP servers from its own settings files",
        );
    }
    let wrap = |n: &str| format!("${{env:{n}}}");
    let mut all = Map::new();
    for s in &set.launches {
        let headers: Map<_, _> = s
            .spec
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(mcp::rewrite(v, &wrap))))
            .collect();
        let url = mcp::rewrite(&s.spec.url, &wrap);
        all.insert(s.key.clone(), json!({ "url": url, "headers": headers }));
    }
    McpArgs {
        home_files: vec![(BOB_FILE.to_owned(), json!({ "mcpServers": all }))],
        ..McpArgs::default()
    }
}

/// Runtimes that take no servers from Amaru: each is skipped, with why.
pub fn unsupported(servers: &[McpLaunch], why: &str) -> McpArgs {
    McpArgs {
        skipped: servers
            .iter()
            .map(|s| (s.key.clone(), why.to_owned()))
            .collect(),
        ..McpArgs::default()
    }
}

#[cfg(test)]
mod tests;
