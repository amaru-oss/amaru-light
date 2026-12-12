#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `amaru serve` end to end: the real daemon, the real `gh` and `git`,
//! against simhub (a stand-in for GitHub) and a scripted agent.
//!
//! These tests need `gh` and Git 2.38 or later, so they are ignored by
//! `cargo test`; run them with `make itest`.

use serde_json::Value;
use simhub::{Item, Simhub};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::{Child, Command};

const BOT_TOKEN: &str = "bot-token";

/// Answers like Claude Code: signed in, and on each turn it changes
/// `feature.txt`, commits, and writes its result.
const AGENT: &str = r#"#!/bin/sh
if [ "$1 $2" = "auth status" ]; then echo "Logged in"; exit 0; fi
prompt=$(cat)
c() { git -c user.name=agent -c user.email=agent@example.com "$@"; }
mkdir -p .amaru
case "$prompt" in
  *'"contract": 2'*) echo step >> feature.txt; c add feature.txt; c commit -qm step
    echo '{"contract":2,"outcome":"completed","summary":"Did the step","files":["feature.txt"]}' > .amaru/result.json ;;
  *"You are working on issue"*) echo done >> feature.txt; c add feature.txt; c commit -qm feature
    echo '{"status":"done","summary":"Added the feature","complete":true,"files":["feature.txt"]}' > .amaru/result.json ;;
  *) echo '{"status":"done","summary":"Nothing to change","files":["feature.txt"]}' > .amaru/result.json ;;
esac
echo '{"type":"system","subtype":"init","session_id":"sess-1"}'
echo '{"type":"result","is_error":false,"result":"ok","session_id":"sess-1"}'
"#;

/// A running `amaru serve` and the simhub it talks to.
struct World {
    dir: tempfile::TempDir,
    hub: Simhub,
    port: u16,
    daemon: Option<Child>,
}

impl World {
    /// simhub with `me/app`, the person `me`, the bot `bot` (no write
    /// access, so it works from the fork `bot/app`), and the daemon's files.
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let hub = Simhub::start(dir.path()).await.unwrap();
        hub.add_user("me", "me-token");
        hub.add_user("bot", BOT_TOKEN);
        hub.create_repo("me/app", &[("README", "hi\n")])
            .await
            .unwrap();
        let port = free_port();
        write_files(dir.path(), port);
        Self {
            dir,
            hub,
            port,
            daemon: None,
        }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn start(&mut self) {
        let log = std::fs::File::create(self.root().join("daemon.log")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_amaru"));
        command
            .arg("--config")
            .arg(self.root().join("daemon.yaml"))
            .arg("serve")
            .current_dir(self.root())
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .kill_on_drop(true);
        isolate(&mut command, self.root(), &self.hub);
        self.daemon = Some(command.spawn().unwrap());
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.root().join("daemon.log")).unwrap_or_default()
    }

    async fn tickets(&self) -> Vec<Value> {
        let url = format!("http://127.0.0.1:{}/api/tickets", self.port);
        let out = Command::new("curl")
            .args(["-sS", "--noproxy", "*", "--max-time", "5", &url])
            .output()
            .await
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_default()
    }

    /// Wait until the ticket for issue `number` is in `state`.
    async fn wait_for(&self, number: u64, state: &str) -> Value {
        for _ in 0..240 {
            let tickets = self.tickets().await;
            let found = tickets.iter().find(|t| t["number"] == number);
            if let Some(ticket) = found.filter(|t| t["state"] == state) {
                return ticket.clone();
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let tickets = self.tickets().await;
        panic!(
            "ticket {number} never reached {state}: {tickets:#?}\n--- daemon log ---\n{}\n--- simhub ---\n{:#?}",
            self.log(),
            self.hub.requests()
        );
    }
}

/// What the host may set that must not reach the daemon.
const UNSET: [&str; 12] = [
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "AMARU_CONFIG",
    "AMARU_STATE_DIR",
    "AMARU_LISTEN",
    "AMARU_WEB_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
];

/// The environment of the daemon: only simhub, the local repositories and
/// a home of its own, whatever the host has.
fn isolate(command: &mut Command, root: &Path, hub: &Simhub) {
    for name in UNSET {
        command.env_remove(name);
    }
    let remotes = format!("file://{}/", hub.remotes().display());
    let home = root.join("home").display().to_string();
    let gh_config = root.join("gh").display().to_string();
    let proxy = hub.proxy();
    let set = [
        ("HOME", home.as_str()),
        ("GH_HOST", "github.localhost"),
        ("GH_TOKEN", BOT_TOKEN),
        ("GH_CONFIG_DIR", gh_config.as_str()),
        ("GH_NO_UPDATE_NOTIFIER", "1"),
        ("GH_PROMPT_DISABLED", "1"),
        ("HTTP_PROXY", proxy.as_str()),
        ("http_proxy", proxy.as_str()),
        ("NO_PROXY", ""),
        ("no_proxy", ""),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", &format!("url.{remotes}.insteadOf")),
        ("GIT_CONFIG_VALUE_0", "https://github.com/"),
    ];
    command.envs(set);
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn write_files(root: &Path, port: u16) {
    let agent = root.join("agent");
    std::fs::write(&agent, AGENT).unwrap();
    std::fs::set_permissions(&agent, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    let daemon = format!(
        "state_dir: state\npoll_interval: 1s\ngh: gh\nbot_login: bot\nweb: {{listen: \"127.0.0.1:{port}\"}}\n\
         agents:\n  claude: {{driver: claude, command: \"{}\"}}\nprojects: [project.yaml]\nguard: {{enabled: false}}\n",
        agent.display()
    );
    std::fs::write(root.join("daemon.yaml"), daemon).unwrap();
    let project = "repo: me/app\nfork: bot/app\nagent: claude\nintake: {labels: [amaru]}\n\
                   review: {reviewers: [me]}\nchecks:\n  - {name: check, run: \"test -f feature.txt\"}\n";
    std::fs::write(root.join("project.yaml"), project).unwrap();
}

fn issue(title: &str, labels: &[&str]) -> Item {
    Item {
        title: title.into(),
        body: "Please add it".into(),
        user: "me".into(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        ..Item::default()
    }
}

async fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[tokio::test]
#[ignore = "needs gh; run with make itest"]
async fn takes_a_labelled_issue_to_a_merged_pull_request() {
    let mut world = World::new().await;
    let labelled = issue("Add a feature", &["amaru"]);
    let number = world.hub.open_issue("me/app", labelled).unwrap();
    let other = issue("Not for the bot", &[]);
    world.hub.open_issue("me/app", other).unwrap();
    world.start();
    let ticket = world.wait_for(number, "AWAITING_REVIEW").await;
    let pr = opened_from_the_fork(&world, number, &ticket).await;

    // A person merges it: main moves, the issue closes, the ticket ends.
    world.hub.merge("me/app", pr).await.unwrap();
    world.wait_for(number, "DONE").await;
    let upstream = world.hub.repo_path("me/app");
    let merged = git(&upstream, &["show", "main:feature.txt"]).await;
    assert!(merged.contains("done"), "{merged}");
    assert!(!world.hub.item("me/app", number).unwrap().open);
    let tickets = world.tickets().await;
    assert_eq!(tickets.len(), 1, "only the labelled issue: {tickets:#?}");
    world.hub.check_no_unknown().unwrap();
}

/// The bot has no write access: its branch is on its fork, the pull request
/// upstream, and it closes the issue. Gives back the pull request number.
async fn opened_from_the_fork(world: &World, number: u64, ticket: &Value) -> u64 {
    let branch = ticket["branch"].as_str().unwrap();
    let pulls = world.hub.pulls("me/app");
    assert_eq!(pulls.len(), 1, "{pulls:#?}");
    let pr = pulls[0].pr.clone().unwrap();
    let head = (pr.head_repo.as_str(), pr.head_ref.as_str());
    assert_eq!(head, ("bot/app", branch));
    let body = &pulls[0].body;
    assert!(body.contains(&format!("#{number}")), "{body}");
    assert_eq!(ticket["pr_number"], pulls[0].number);
    let upstream = world.hub.repo_path("me/app");
    assert_eq!(git(&upstream, &["branch", "--list", branch]).await, "");
    pulls[0].number
}
