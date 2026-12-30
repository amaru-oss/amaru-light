use super::*;

fn stdio(command: &str) -> McpServerSpec {
    McpServerSpec {
        name: " Playwright ".into(),
        command: command.into(),
        args: vec!["-y".into(), " ".into(), "@playwright/mcp".into()],
        ..McpServerSpec::default()
    }
}

fn http(url: &str) -> McpServerSpec {
    McpServerSpec {
        name: "Context7".into(),
        transport: McpTransport::Http,
        url: url.into(),
        headers: [(
            "CONTEXT7_API_KEY".to_owned(),
            "${CONTEXT7_API_KEY}".to_owned(),
        )]
        .into(),
        ..McpServerSpec::default()
    }
}

#[test]
fn clean_trims_and_drops_empty_arguments() {
    let spec = stdio(" npx ").clean().unwrap();
    assert_eq!(spec.name, "Playwright");
    assert_eq!(spec.command, "npx");
    assert_eq!(spec.args, ["-y", "@playwright/mcp"]);
}

#[test]
fn a_server_needs_the_fields_of_its_transport() {
    assert!(stdio("").clean().is_err());
    let mut both = stdio("npx");
    both.url = "https://example.test/mcp".into();
    assert!(both.clean().is_err());
    let mut with_command = http("https://example.test/mcp");
    with_command.command = "npx".into();
    assert!(with_command.clean().is_err());
}

#[test]
fn http_needs_https_except_on_this_machine() {
    assert!(http("https://mcp.example.test/mcp").clean().is_ok());
    assert!(http("http://localhost:8080/mcp").clean().is_ok());
    assert!(http("http://127.0.0.1/mcp").clean().is_ok());
    assert!(http("http://[::1]:9000").clean().is_ok());
    assert!(http("http://mcp.example.test/mcp").clean().is_err());
    assert!(http("ftp://x").clean().is_err());
    // The host itself must be this machine, not a name that starts like it.
    for remote in [
        "http://localhost.example.com/mcp",
        "http://localhost@example.com/mcp",
        "http://127.0.0.1.nip.io/mcp",
        "http://localhost:/mcp",
    ] {
        assert!(http(remote).clean().is_err(), "{remote}");
    }
}

#[test]
fn references_must_name_secrets() {
    let mut spec = http("https://example.test/mcp");
    spec.headers.insert("X".into(), "${lower}".into());
    assert!(spec.clone().clean().is_err());
    spec.headers.insert("X".into(), "${OPEN".into());
    assert!(spec.clone().clean().is_err());
    spec.headers.insert("X".into(), "Bearer ${GH_TOKEN}".into());
    let names = spec.clean().unwrap().secrets().unwrap();
    assert_eq!(
        names.into_iter().collect::<Vec<_>>(),
        ["CONTEXT7_API_KEY", "GH_TOKEN"]
    );
}

#[test]
fn names_of_variables_and_headers_are_checked() {
    let mut spec = stdio("npx");
    spec.env.insert("1BAD".into(), "x".into());
    assert!(spec.clean().is_err());
    let mut spec = http("https://example.test/mcp");
    spec.headers.insert("Bad Header".into(), "x".into());
    assert!(spec.clean().is_err());
}

#[test]
fn values_are_one_line() {
    let mut spec = stdio("npx");
    spec.env.insert("A".into(), "x\ny".into());
    assert!(spec.clean().is_err());
}

#[test]
fn docs_url_is_https() {
    let mut spec = stdio("npx");
    spec.docs_url = Some("http://example.test".into());
    assert!(spec.clone().clean().is_err());
    spec.docs_url = Some("  ".into());
    assert_eq!(spec.clean().unwrap().docs_url, None);
}

#[test]
fn expand_fills_secrets_and_fails_on_a_missing_one() {
    let lookup = |n: &str| (n == "GH_TOKEN").then(|| "ghp_x".to_owned());
    assert_eq!(
        expand("Bearer ${GH_TOKEN}", &lookup).as_deref(),
        Some("Bearer ghp_x")
    );
    assert_eq!(expand("${OTHER}", &lookup), None);
    assert_eq!(expand("plain", &lookup).as_deref(), Some("plain"));
}

#[test]
fn rewrite_changes_the_reference_syntax() {
    let wrap = |n: &str| format!("{{env:{n}}}");
    assert_eq!(
        rewrite("Bearer ${GH_TOKEN}", &wrap),
        "Bearer {env:GH_TOKEN}"
    );
}

#[test]
fn redact_hides_secret_values() {
    let text = "401 for token ghp_secret123";
    assert_eq!(redact(text, &["ghp_secret123".into()]), "401 for token •••");
}

#[test]
fn active_servers_follow_the_role_and_profile() {
    let role = vec!["context7".to_owned(), "github".to_owned()];
    let profile = vec![
        ProfileMcpServer {
            server: "github".into(),
            project: Some("acme/web".into()),
            active: false,
        },
        ProfileMcpServer {
            server: "playwright".into(),
            project: None,
            active: true,
        },
    ];
    assert_eq!(
        active_servers(&role, &profile, "Acme/Web"),
        ["context7", "playwright"]
    );
    assert_eq!(
        active_servers(&role, &profile, "acme/api"),
        ["context7", "github", "playwright"]
    );
}

#[test]
fn catalog_leaves_out_an_optional_secret_that_is_not_set() {
    let entry = catalog::entry("context7").unwrap();
    let without = catalog::spec(&entry, &|_| false);
    assert!(without.headers.is_empty());
    let with = catalog::spec(&entry, &|_| true);
    assert_eq!(with.headers["CONTEXT7_API_KEY"], "${CONTEXT7_API_KEY}");
    assert!(with.clean().is_ok());
}

#[test]
fn the_catalog_github_server_uses_its_own_token_not_the_daemons() {
    let entry = catalog::entry("github").unwrap();
    let spec = catalog::spec(&entry, &|_| true);
    let auth = &spec.headers["Authorization"];
    assert!(auth.contains("GITHUB_MCP_TOKEN"), "{auth}");
    assert!(!auth.contains("GH_TOKEN"), "{auth}");
}

#[test]
fn every_catalog_entry_is_valid() {
    for entry in catalog::entries() {
        let spec = catalog::spec(&entry, &|_| true);
        assert!(catalog::same_address(&entry, &spec), "{}", entry.key);
        let cleaned = spec.clean();
        assert!(cleaned.is_ok(), "{}: {:?}", entry.key, cleaned.err());
    }
}
