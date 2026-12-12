#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `amaru serve` end to end: the real daemon, the real `gh` and `git`,
//! against simhub (a stand-in for GitHub) and simhub-agent (a scripted
//! agent CLI).
//!
//! These tests need `gh`, Git 2.38 or later and the simhub-agent binary, so
//! they are ignored by `cargo test`; run them with `make itest`.

use serde_json::{Value, json};
use simhub::{Item, Simhub};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::{Child, Command};

const BOT_TOKEN: &str = "bot-token";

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

/// The daemon's project: which driver runs the agent, and its check.
struct Setup {
    driver: &'static str,
    check: &'static str,
}

const DEFAULT: Setup = Setup {
    driver: "claude",
    check: "test -f feature.txt",
};

/// A running `amaru serve`, the simhub it talks to and the scripted agent.
struct World {
    dir: tempfile::TempDir,
    hub: Simhub,
    port: u16,
    daemon: Option<Child>,
}

impl World {
    /// simhub with `me/app`, the person `me`, the bot `bot` (no write
    /// access, so it works from the fork `bot/app`), and the daemon's files.
    async fn new(setup: &Setup) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let hub = Simhub::start(dir.path()).await.unwrap();
        hub.add_user("me", "me-token");
        hub.add_user("bot", BOT_TOKEN);
        hub.create_repo("me/app", &[("README", "hi\n")])
            .await
            .unwrap();
        let port = free_port();
        write_files(dir.path(), port, setup);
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

    /// What the agent does, turn by turn (see simhub-agent).
    fn scenario(&self, scenario: &Value) {
        let path = self.root().join("agent/scenario.json");
        std::fs::write(path, scenario.to_string()).unwrap();
    }

    /// The turns the agent took, in order.
    fn turns(&self) -> Vec<Value> {
        let log = self.root().join("agent/turns.jsonl");
        let text = std::fs::read_to_string(log).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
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
            "ticket {number} never reached {state}: {tickets:#?}\n--- agent turns ---\n{:#?}\n--- daemon log ---\n{}\n--- simhub ---\n{:#?}",
            self.turns(),
            self.log(),
            self.hub.requests()
        );
    }

    /// Open a labelled issue for the bot, start the daemon, and wait until
    /// the issue has a pull request.
    async fn issue_to_pull_request(&mut self) -> (u64, Value) {
        let number = self
            .hub
            .open_issue("me/app", issue("Add a feature", &["amaru"]));
        let number = number.unwrap();
        self.start();
        (number, self.wait_for(number, "AWAITING_REVIEW").await)
    }
}

/// simhub-agent, built next to this test by `make itest`.
fn agent_binary() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().and_then(Path::parent).unwrap();
    let agent = dir.join("simhub-agent");
    assert!(
        agent.exists(),
        "{} is missing: run make itest",
        agent.display()
    );
    agent
}

/// The environment of the daemon: only simhub, the local repositories and
/// a home of its own, whatever the host has.
fn isolate(command: &mut Command, root: &Path, hub: &Simhub) {
    for name in UNSET {
        command.env_remove(name);
    }
    let remotes = format!("file://{}/", hub.remotes().display());
    let path = |name: &str| root.join(name).display().to_string();
    let (home, gh_config, agent) = (path("home"), path("gh"), path("agent"));
    let proxy = hub.proxy();
    let set = [
        ("HOME", home.as_str()),
        ("SIMHUB_AGENT", agent.as_str()),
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

fn write_files(root: &Path, port: u16, setup: &Setup) {
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::fs::create_dir_all(root.join("agent")).unwrap();
    let driver = setup.driver;
    let daemon = format!(
        "state_dir: state\npoll_interval: 1s\ngh: gh\nbot_login: bot\nweb: {{listen: \"127.0.0.1:{port}\"}}\n\
         agents:\n  {driver}: {{driver: {driver}, command: \"{}\"}}\nprojects: [project.yaml]\nguard: {{enabled: false}}\n",
        agent_binary().display()
    );
    std::fs::write(root.join("daemon.yaml"), daemon).unwrap();
    let project = format!(
        "repo: me/app\nfork: bot/app\nagent: {driver}\nintake: {{labels: [amaru]}}\n\
         review: {{reviewers: [me]}}\nchecks:\n  - {{name: check, run: \"{}\"}}\n",
        setup.check
    );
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
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {error}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn kinds(world: &World) -> Vec<String> {
    let turns = world.turns();
    turns
        .iter()
        .map(|t| t["kind"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn takes_a_labelled_issue_to_a_merged_pull_request() {
    let mut world = World::new(&DEFAULT).await;
    let other = issue("Not for the bot", &[]);
    world.hub.open_issue("me/app", other).unwrap();
    let (number, ticket) = world.issue_to_pull_request().await;
    let pr = opened_from_the_fork(&world, number, &ticket).await;
    assert_eq!(kinds(&world), ["implement"]);

    // A person merges it: main moves, the issue closes, the ticket ends.
    world.hub.merge("me/app", pr).await.unwrap();
    world.wait_for(number, "DONE").await;
    let upstream = world.hub.repo_path("me/app");
    let merged = git(&upstream, &["show", "main:feature.txt"]).await;
    assert_eq!(merged, "done");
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

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn every_driver_takes_an_issue_to_a_pull_request() {
    for driver in ["codex", "bob", "opencode"] {
        let setup = Setup { driver, ..DEFAULT };
        let mut world = World::new(&setup).await;
        let (number, ticket) = world.issue_to_pull_request().await;
        opened_from_the_fork(&world, number, &ticket).await;
        let turns = world.turns();
        assert!(turns.iter().all(|t| t["driver"] == driver), "{turns:#?}");
        assert_eq!(kinds(&world), ["implement"], "{driver}");
        world.hub.check_no_unknown().unwrap();
    }
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn fixes_a_failing_check_in_the_same_session() {
    let setup = Setup {
        check: "test -f fixed.txt",
        ..DEFAULT
    };
    let mut world = World::new(&setup).await;
    let fix = json!({ "when": "fix_checks", "files": { "fixed.txt": "fixed\n" } });
    world.scenario(&json!({ "turns": [fix] }));
    let (number, ticket) = world.issue_to_pull_request().await;
    opened_from_the_fork(&world, number, &ticket).await;
    assert_eq!(kinds(&world), ["implement", "fix_checks"]);
    let turns = world.turns();
    let args: Vec<&str> = turns[1]["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        args.windows(2).any(|w| w == ["--resume", "sess-1"]),
        "{args:?}"
    );
    let fork = world.hub.repo_path("bot/app");
    let branch = ticket["branch"].as_str().unwrap();
    let pushed = git(&fork, &["show", &format!("{branch}:fixed.txt")]).await;
    assert_eq!(pushed, "fixed");
}
