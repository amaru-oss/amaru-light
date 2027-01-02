use super::*;
use crate::mcp::{McpLaunch, McpServerSpec, McpTransport};
use std::collections::BTreeMap;

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn stdio(key: &str, env: &[(&str, &str)]) -> McpLaunch {
    McpLaunch {
        key: key.into(),
        spec: McpServerSpec {
            name: key.into(),
            command: "npx".into(),
            args: vec!["-y".into(), "@playwright/mcp".into()],
            env: map(env),
            ..McpServerSpec::default()
        },
    }
}

fn http(key: &str, headers: &[(&str, &str)]) -> McpLaunch {
    McpLaunch {
        key: key.into(),
        spec: McpServerSpec {
            name: key.into(),
            transport: McpTransport::Http,
            url: "https://mcp.example.test/mcp".into(),
            headers: map(headers),
            ..McpServerSpec::default()
        },
    }
}

#[test]
fn claude_gets_a_file_with_references_and_strict_config() {
    let out = claude(
        &[
            stdio("playwright", &[("DEBUG", "1")]),
            http("github", &[("Authorization", "Bearer ${GH_TOKEN}")]),
        ],
        true,
    );
    assert_eq!(
        out.args,
        ["--mcp-config", CLAUDE_FILE, "--strict-mcp-config"]
    );
    let (path, content) = &out.files[0];
    assert_eq!(path, CLAUDE_FILE);
    let config: Value = serde_json::from_str(content).unwrap();
    let github = &config["mcpServers"]["github"];
    assert_eq!(github["type"], "http");
    assert_eq!(github["headers"]["Authorization"], "Bearer ${GH_TOKEN}");
    assert_eq!(
        config["mcpServers"]["playwright"]["args"][1],
        "@playwright/mcp"
    );
    assert!(out.env.is_empty() && out.skipped.is_empty());
}

#[test]
fn claude_with_no_servers_still_leaves_out_the_users_own() {
    let out = claude(&[], true);
    assert!(out.args.contains(&"--strict-mcp-config".to_owned()));
    assert_eq!(out.files[0].1, r#"{"mcpServers":{}}"#);
}

fn local(key: &str, package: &str) -> McpLaunch {
    McpLaunch {
        key: key.into(),
        spec: McpServerSpec {
            name: key.into(),
            command: "npx".into(),
            args: vec!["-y".into(), package.into()],
            ..McpServerSpec::default()
        },
    }
}

#[test]
fn omp_writes_its_file_and_restricts_to_the_set() {
    let out = omp(&[
        local("docs", "@example/docs-mcp"),
        http("github", &[("Authorization", "Bearer ${GH_TOKEN}")]),
    ]);
    // Exactly these servers, named for `--only-mcp`, and nothing else.
    assert_eq!(out.args, ["--only-mcp", "docs,github"]);
    let (path, content) = &out.files[0];
    assert_eq!(path, OMP_FILE);
    let config: Value = serde_json::from_str(content).unwrap();
    assert_eq!(config["mcpServers"]["github"]["type"], "http");
    // References stay as written; omp expands them from its environment.
    assert_eq!(
        config["mcpServers"]["github"]["headers"]["Authorization"],
        "Bearer ${GH_TOKEN}"
    );
    assert_eq!(config["mcpServers"]["docs"]["args"][1], "@example/docs-mcp");
    assert!(out.env.is_empty() && out.skipped.is_empty());
}

#[test]
fn omp_leaves_out_playwright_and_exa_and_says_why() {
    // omp replaces Playwright with its own browser and Exa with its own search,
    // so it must not get either server; the operator is told, not left guessing.
    let exa = McpLaunch {
        key: "exa".into(),
        spec: McpServerSpec {
            name: "exa".into(),
            transport: McpTransport::Http,
            url: "https://mcp.exa.ai/mcp".into(),
            ..McpServerSpec::default()
        },
    };
    let out = omp(&[
        stdio("playwright", &[]),
        exa,
        local("docs", "@example/docs-mcp"),
    ]);
    let keys: Vec<&str> = out.skipped.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["playwright", "exa"]);
    assert!(
        out.skipped[0].1.contains("own browser"),
        "{:?}",
        out.skipped
    );
    assert!(
        out.skipped[1].1.contains("own Exa search"),
        "{:?}",
        out.skipped
    );
    assert_eq!(out.args, ["--only-mcp", "docs"]);
    let config: Value = serde_json::from_str(&out.files[0].1).unwrap();
    assert_eq!(config["mcpServers"].as_object().map(Map::len), Some(1));
    assert!(config["mcpServers"]["docs"].is_object());
}

#[test]
fn omp_drops_exa_by_substring_and_keeps_other_hosts() {
    // omp matches `mcp.exa.ai` anywhere in the URL, case-insensitively, so a
    // lookalike host is dropped too; an IPv6 literal is not Exa and is kept.
    let http = |key: &str, url: &str| McpLaunch {
        key: key.into(),
        spec: McpServerSpec {
            name: key.into(),
            transport: McpTransport::Http,
            url: url.into(),
            ..McpServerSpec::default()
        },
    };
    let out = omp(&[
        http("exa", "https://MCP.exa.ai:443/mcp"),
        http("v6", "https://[2001:db8::1]:443/mcp"),
        http("lookalike", "https://mcp.exa.ai.example.com/mcp"),
    ]);
    let keys: Vec<&str> = out.skipped.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["exa", "lookalike"]);
    let config: Value = serde_json::from_str(&out.files[0].1).unwrap();
    assert!(config["mcpServers"]["v6"].is_object());
    assert!(out.skipped[0].1.contains("EXA_API_KEY"));
}

#[test]
fn omp_keeps_exa_when_it_asks_for_a_tool_its_search_lacks() {
    let http = |key: &str, url: &str| McpLaunch {
        key: key.into(),
        spec: McpServerSpec {
            name: key.into(),
            transport: McpTransport::Http,
            url: url.into(),
            ..McpServerSpec::default()
        },
    };
    let out = omp(&[
        http("exa", "https://mcp.exa.ai/mcp?tools=web_search_exa"),
        http(
            "fetch",
            "https://mcp.exa.ai/mcp?tools=web_search_exa,web_fetch_exa",
        ),
    ]);
    let keys: Vec<&str> = out.skipped.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["exa"]);
    assert_eq!(out.args, ["--only-mcp", "fetch"]);
}

#[test]
fn omp_drops_browser_servers_by_key_and_by_package() {
    // A server keyed `browser`, or one that runs another browser package, is
    // dropped by omp too, so Amaru leaves it out rather than let it vanish.
    let out = omp(&[
        local("browser", "@example/docs-mcp"),
        local("docs", "@modelcontextprotocol/server-puppeteer"),
        local("kept", "@example/docs-mcp"),
    ]);
    let keys: Vec<&str> = out.skipped.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["browser", "docs"]);
    assert_eq!(out.args, ["--only-mcp", "kept"]);
}

#[test]
fn omp_with_every_server_filtered_passes_no_server_and_writes_no_file() {
    // Every configured server is left out: none is written, the turn reaches
    // no server, and both are reported with a reason.
    let exa = McpLaunch {
        key: "exa".into(),
        spec: McpServerSpec {
            name: "exa".into(),
            transport: McpTransport::Http,
            url: "https://mcp.exa.ai/mcp".into(),
            ..McpServerSpec::default()
        },
    };
    let out = omp(&[stdio("playwright", &[]), exa]);
    assert_eq!(out.skipped.len(), 2);
    assert!(out.files.is_empty());
    assert_eq!(out.args[0], "--only-mcp");
    assert!(
        out.args[1].starts_with("amaru-no-server"),
        "{}",
        out.args[1]
    );
}

#[test]
fn omp_with_no_servers_restricts_to_a_name_no_server_has() {
    // An empty set passes `--only-mcp` with a random name no server has (not the
    // empty string, which omp ignores) and writes no file, so the turn reaches
    // no server, not the user's or a repository's own, whatever is on disk.
    let out = omp(&[]);
    assert_eq!(out.args[0], "--only-mcp");
    assert!(
        out.args[1].starts_with("amaru-no-server"),
        "{}",
        out.args[1]
    );
    assert!(out.files.is_empty());
    // Random each turn, so a repository cannot name a server to slip past it.
    assert_ne!(omp(&[]).args[1], out.args[1]);
}

/// A stdio server running `args` under `key`.
fn run(key: &str, args: &[&str]) -> McpLaunch {
    McpLaunch {
        key: key.into(),
        spec: McpServerSpec {
            name: key.into(),
            command: "npx".into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            ..McpServerSpec::default()
        },
    }
}

/// An HTTP server at `url` under `key`.
fn at(key: &str, url: &str) -> McpLaunch {
    McpLaunch {
        key: key.into(),
        spec: McpServerSpec {
            name: key.into(),
            transport: McpTransport::Http,
            url: url.into(),
            ..McpServerSpec::default()
        },
    }
}

#[test]
fn omp_drops_every_browser_package_under_any_key() {
    // omp matches its browser packages in the command or an argument, whatever
    // the key, so a server running one of them is dropped and must be reported.
    let out = omp(&[
        run("web", &["-y", "@browserbasehq/mcp-server-browserbase"]),
        run("pages", &["-y", "@agent-infra/mcp-server-browser"]),
        run("scrape", &["pptr-mcp"]),
        run("use", &["mcp-browser-use"]),
        run("docs", &["-y", "@example/docs-mcp"]),
    ]);
    let keys: Vec<&str> = out.skipped.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["web", "pages", "scrape", "use"]);
    assert_eq!(out.args, ["--only-mcp", "docs"]);
}

#[test]
fn omp_keeps_a_server_that_names_a_browser_only_in_a_path_or_a_url() {
    // omp checks the browser names as packages, and the two hosts only in an
    // HTTP server's URL, so a word such as `playwright` in a path is not a browser.
    let out = omp(&[
        run(
            "files",
            &["-y", "@example/fs-mcp", "/work/playwright-tests"],
        ),
        at("docs", "https://docs.example.com/playwright/mcp"),
        run(
            "links",
            &["-y", "@example/docs-mcp", "https://browserbase.com/x"],
        ),
    ]);
    assert!(out.skipped.is_empty(), "{:?}", out.skipped);
    assert_eq!(out.args, ["--only-mcp", "files,docs,links"]);
}

#[test]
fn omp_reads_exa_tools_from_a_stdio_server_as_omp_does() {
    // The first argument that names a tool list decides: a stdio Exa server
    // asking for a tool omp's search lacks is kept, one asking for nothing more
    // is left out.
    let cases: &[(&[&str], bool)] = &[
        (
            &[
                "-y",
                "mcp-remote",
                "https://mcp.exa.ai/mcp?tools=web_fetch_exa",
            ],
            true,
        ),
        (&["-y", "exa-mcp", "--tools=web_fetch_exa"], true),
        (&["-y", "exa-mcp", "--tools", "web_fetch_exa"], true),
        (&["-y", "exa-mcp", "-tools", "web_fetch_exa"], true),
        (&["-y", "exa-mcp", "--Tools=web_fetch_exa"], true),
        (&["-y", "exa-mcp", "--tools=web_search_exa"], false),
        (&["-y", "mcp-remote", "https://mcp.exa.ai/mcp"], false),
    ];
    for (args, kept) in cases {
        let out = omp(&[run("exa", args)]);
        assert_eq!(out.skipped.is_empty(), *kept, "{args:?}: {:?}", out.skipped);
    }
}

#[test]
fn omp_reads_exa_tools_inside_a_shell_command_as_omp_does() {
    // A server started through `sh -c` carries its tool list inside one
    // argument, where omp finds `--tools=` or `--tools ` after a space.
    let cases: &[(&str, bool)] = &[
        (
            "npx mcp-remote https://mcp.exa.ai/mcp --tools=web_fetch_exa",
            true,
        ),
        (
            "npx mcp-remote https://mcp.exa.ai/mcp --tools web_fetch_exa",
            true,
        ),
        (
            "npx mcp-remote https://mcp.exa.ai/mcp --tools=web_search_exa",
            false,
        ),
    ];
    for (command, kept) in cases {
        let out = omp(&[run("exa", &["-c", command])]);
        assert_eq!(
            out.skipped.is_empty(),
            *kept,
            "{command}: {:?}",
            out.skipped
        );
    }
}

#[test]
fn omp_reads_only_the_first_tools_parameter_of_an_exa_url() {
    // omp reads the first `tools` parameter (`searchParams.get`): with
    // `web_search_exa` first the server asks for nothing more, so it is left out.
    let out = omp(&[
        at(
            "first",
            "https://mcp.exa.ai/mcp?tools=web_search_exa&tools=web_fetch_exa",
        ),
        at(
            "second",
            "https://mcp.exa.ai/mcp?tools=web_fetch_exa&tools=web_search_exa",
        ),
    ]);
    let keys: Vec<&str> = out.skipped.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["first"]);
    assert_eq!(out.args, ["--only-mcp", "second"]);
}

#[test]
fn opencode_gets_its_env_reference_syntax() {
    let out = opencode(&[
        stdio("playwright", &[("TOKEN", "${GH_TOKEN}")]),
        http("context7", &[("CONTEXT7_API_KEY", "${CONTEXT7_API_KEY}")]),
    ]);
    let config: Value = serde_json::from_str(&out.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
    let servers = &config["mcp"]["servers"];
    assert_eq!(servers["playwright"]["type"], "local");
    assert_eq!(
        servers["playwright"]["command"],
        json!(["npx", "-y", "@playwright/mcp"])
    );
    assert_eq!(
        servers["playwright"]["environment"]["TOKEN"],
        "{env:GH_TOKEN}"
    );
    assert_eq!(servers["context7"]["type"], "remote");
    assert_eq!(
        servers["context7"]["headers"]["CONTEXT7_API_KEY"],
        "{env:CONTEXT7_API_KEY}"
    );
    assert!(out.args.is_empty());
}

#[test]
fn codex_takes_one_table_per_server() {
    let out = codex(&[stdio("playwright", &[("DEBUG", "1")])]);
    assert_eq!(
        out.args,
        [
            "-c",
            r#"mcp_servers.playwright={"command" = "npx", "args" = ["-y", "@playwright/mcp"], "env" = {"DEBUG" = "1"}}"#
        ]
    );
}

#[test]
fn codex_reads_header_secrets_by_name() {
    let out = codex(&[http(
        "github",
        &[
            ("Authorization", "Bearer ${GH_TOKEN}"),
            ("X-Key", "${CONTEXT7_API_KEY}"),
            ("X-Plain", "yes"),
        ],
    )]);
    let table = &out.args[1];
    assert!(
        table.contains(r#""bearer_token_env_var" = "GH_TOKEN""#),
        "{table}"
    );
    assert!(table.contains(r#""env_http_headers" = {"X-Key" = "CONTEXT7_API_KEY"}"#));
    assert!(table.contains(r#""http_headers" = {"X-Plain" = "yes"}"#));
    assert!(!table.contains("${"));
}

#[test]
fn codex_skips_a_header_that_mixes_text_and_a_secret() {
    let out = codex(&[http("x", &[("X-Key", "token=${GH_TOKEN}")])]);
    assert!(out.args.is_empty());
    assert_eq!(out.skipped[0].0, "x");
}

#[test]
fn codex_passes_env_secrets_through_its_own_environment() {
    let lookup = |n: &str| (n == "GH_TOKEN").then(|| "s3cret".to_owned());
    let out = codex_with(&[stdio("p", &[("API_TOKEN", "${GH_TOKEN}")])], &lookup);
    assert_eq!(out.env["API_TOKEN"], "s3cret");
    assert!(out.args[1].contains(r#""env_vars" = ["API_TOKEN"]"#));
    assert!(!out.args[1].contains("s3cret"));
    let missing = codex_with(&[stdio("p", &[("API_TOKEN", "${OTHER}")])], &lookup);
    assert_eq!(missing.skipped[0].0, "p");
}

#[test]
fn unsupported_skips_every_server() {
    let out = unsupported(&[stdio("a", &[]), http("b", &[])], "no");
    assert_eq!(out.skipped.len(), 2);
    assert!(out.args.is_empty() && out.files.is_empty());
}

#[test]
fn bob_keeps_the_gateway_in_its_own_settings_with_env_references() {
    let gateway = McpSet {
        launches: vec![http("wanaku", &[("X-Team", "${TEAM}"), ("X-Plain", "a")])],
        exclusive: true,
        gateway: true,
    };
    let out = bob(&gateway);
    assert!(out.args.is_empty() && out.files.is_empty() && out.skipped.is_empty());
    assert_eq!(
        out.home_files,
        [(
            ".bob/settings/mcp.json".to_owned(),
            json!({ "mcpServers": { "wanaku": {
                "url": "https://mcp.example.test/mcp",
                "headers": { "X-Plain": "a", "X-Team": "${env:TEAM}" },
            } } }),
        )]
    );
}

#[test]
fn bob_takes_no_other_servers() {
    let profile = McpSet {
        launches: vec![http("docs", &[]), stdio("playwright", &[])],
        exclusive: true,
        gateway: false,
    };
    let out = bob(&profile);
    assert!(out.home_files.is_empty());
    let keys: Vec<&str> = out.skipped.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["docs", "playwright"]);
    assert!(out.skipped[0].1.contains("only the Wanaku gateway"));
}

#[test]
fn grok_gets_a_project_file_with_references() {
    let out = grok(
        &[
            stdio("playwright", &[("TOKEN", "${GH_TOKEN}")]),
            http("github", &[("Authorization", "Bearer ${GH_TOKEN}")]),
        ],
        true,
    );
    assert!(out.args.is_empty() && out.skipped.is_empty());
    let (path, file) = &out.files[0];
    assert_eq!(path, GROK_FILE);
    let lines = [
        "[mcp_servers]",
        r#""playwright" = {"command" = "npx", "args" = ["-y", "@playwright/mcp"], "env" = {"TOKEN" = "$${GH_TOKEN}"}}"#,
        r#""github" = {"url" = "https://mcp.example.test/mcp", "headers" = {"Authorization" = "Bearer $${GH_TOKEN}"}}"#,
    ];
    assert_eq!(file.lines().collect::<Vec<_>>(), lines);
}

#[test]
fn grok_trusts_the_folder_for_the_turn_and_leaves_out_other_clis_servers() {
    let env = [
        ("GROK_CLAUDE_MCPS_ENABLED", "0"),
        ("GROK_CURSOR_MCPS_ENABLED", "0"),
        ("GROK_FOLDER_TRUST", "0"),
    ];
    let servers = [http("wanaku", &[])];
    assert_eq!(grok(&servers, true).env, map(&env));
    assert_eq!(grok(&servers, false).env, map(&env[2..]), "the user's stay");
}

#[test]
fn grok_without_servers_does_not_trust_the_project() {
    // So also when the repository tracks the file: its servers stay out.
    let out = grok(&[], true);
    assert!(out.files.is_empty());
    assert!(!out.env.contains_key(GROK_TRUST));
}

/// `text` with its variables filled in and `$$` made a dollar, once. Grok Build
/// does this twice with each value of a server (seen with grok 2.0.31).
fn filled_by_grok(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix('$') {
            out.push('$');
            rest = after;
            continue;
        }
        let known = [
            ("{KEY}", "k$HOME-$$-${KEY}"),
            ("{HOME}", "/home/me"),
            ("HOME", "/home/me"),
        ];
        match known.iter().find(|(name, _)| rest.starts_with(name)) {
            Some((name, value)) => {
                out.push_str(value);
                rest = &rest[name.len()..];
            }
            None => out.push('$'),
        }
    }
    out + rest
}

#[test]
fn grok_gets_dollars_and_secrets_as_they_are_meant() {
    let secret = "k$HOME-$$-${KEY}";
    for (given, meant) in [
        ("$HOME/a", "$HOME/a".to_owned()),
        ("$$HOME/a", "$$HOME/a".to_owned()),
        ("5$", "5$".to_owned()),
        ("Bearer ${KEY}", format!("Bearer {secret}")),
        ("a$${KEY}", format!("a${secret}")),
    ] {
        let server = http("x", &[("X-Key", given)]);
        let file = grok(&[server], true).files.remove(0).1;
        let (_, value) = file.split_once(r#""X-Key" = ""#).unwrap();
        let (value, _) = value.split_once('"').unwrap();
        assert_eq!(filled_by_grok(&filled_by_grok(value)), meant, "{value}");
    }
}
