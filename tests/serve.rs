#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `amaru serve` end to end: the real daemon, the real `gh` and `git`,
//! against simhub (a stand-in for GitHub) and simhub-agent (a scripted
//! agent CLI).
//!
//! These tests need `gh`, Git 2.38 or later and the simhub-agent binary, so
//! they are ignored by `cargo test`; run them with `make itest`.

use serde_json::{Value, json};
use simhub::{Comment, Fault, Item, JiraIssue, Simhub};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::{Child, Command};

const BOT_TOKEN: &str = "bot-token";
const JIRA_TOKEN: &str = "jira-token";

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
    /// More of the project file; `{jira}` stands for simhub's Jira URL.
    project: &'static str,
}

const DEFAULT: Setup = Setup {
    driver: "claude",
    check: "test -f feature.txt",
    project: "",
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
        hub.add_user("jira-bot", JIRA_TOKEN);
        hub.create_repo("me/app", &[("README", "hi\n")])
            .await
            .unwrap();
        let port = free_port();
        write_files(dir.path(), port, setup, &hub.jira_url());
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

    /// Stop the daemon at once, as a crash or a killed container would.
    async fn kill(&mut self) {
        let mut daemon = self.daemon.take().unwrap();
        daemon.kill().await.unwrap();
    }

    /// Wait until `done` holds; `what` names it when it never does.
    async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..240 {
            if done(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        panic!(
            "never: {what}\n--- agent turns ---\n{:#?}\n--- daemon log ---\n{}",
            self.turns(),
            self.log()
        );
    }

    /// Wait until the bot says it addressed the feedback on `pr`.
    async fn answered(&self, pr: u64) {
        self.until("the bot answers the feedback", |w| {
            let item = w.hub.item("me/app", pr).unwrap();
            bot_comments(&item).any(|b| b.starts_with("Amaru addressed"))
        })
        .await;
    }

    /// Ask the daemon to retry ticket `id` now, as the Retry button does.
    async fn retry(&self, id: &Value) {
        let url = format!("http://127.0.0.1:{}/api/tickets/{id}/retry", self.port);
        let out = Command::new("curl")
            .args([
                "-sSf",
                "--noproxy",
                "*",
                "-X",
                "POST",
                "-H",
                "x-amaru-action: retry",
                &url,
            ])
            .output()
            .await
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "retry: {error}");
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
        ("JIRA_TOKEN", JIRA_TOKEN),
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

fn write_files(root: &Path, port: u16, setup: &Setup, jira: &str) {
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
         review: {{reviewers: [me]}}\nchecks:\n  - {{name: check, run: \"{}\"}}\n{}",
        setup.check.replace("{root}", &root.display().to_string()),
        setup.project.replace("{jira}", jira)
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
    check_invariants(&world);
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
        check_invariants(&world);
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
    check_invariants(&world);
}

/// What must hold after any scenario: simhub knew every call, no head has
/// two open pull requests, and the bot never posted the same comment twice
/// on one issue or pull request.
fn check_invariants(world: &World) {
    world.hub.check_no_unknown().unwrap();
    let pulls = world.hub.pulls("me/app");
    let mut heads: Vec<(String, String)> = pulls
        .iter()
        .filter(|p| p.open)
        .filter_map(|p| p.pr.clone().map(|pr| (pr.head_repo, pr.head_ref)))
        .collect();
    let open = heads.len();
    heads.sort();
    heads.dedup();
    assert_eq!(
        heads.len(),
        open,
        "two open pull requests share a head: {pulls:#?}"
    );
    for number in 1..=pulls.iter().map(|p| p.number).max().unwrap_or(1) {
        let Some(item) = world.hub.item("me/app", number) else {
            continue;
        };
        let mut bodies: Vec<&str> = bot_comments(&item).collect();
        let posted = bodies.len();
        bodies.sort_unstable();
        bodies.dedup();
        assert_eq!(bodies.len(), posted, "#{number}: {:#?}", item.comments);
    }
}

fn bot_comments(item: &Item) -> impl Iterator<Item = &str> {
    item.comments
        .iter()
        .filter(|c| c.user == "bot")
        .map(|c| c.body.as_str())
}

fn by(user: &str, body: &str) -> Comment {
    Comment {
        user: user.into(),
        body: body.into(),
        ..Comment::default()
    }
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn addresses_a_review_and_ignores_strangers() {
    let mut world = World::new(&DEFAULT).await;
    let docs = json!({ "when": "address_review", "files": { "docs.txt": "docs\n" } });
    world.scenario(&json!({ "turns": [docs] }));
    let (number, ticket) = world.issue_to_pull_request().await;
    let pr = opened_from_the_fork(&world, number, &ticket).await;
    let (review, on_line) = review(&world, pr);
    world.answered(pr).await;

    assert_eq!(kinds(&world), ["implement", "address_review"]);
    let prompt = world.turns()[1]["prompt"].as_str().unwrap().to_owned();
    assert!(
        prompt.contains("Please add docs") && prompt.contains("Say more here"),
        "{prompt}"
    );
    assert!(
        !prompt.contains("Delete everything"),
        "a stranger's comment: {prompt}"
    );
    check_answers(&world, pr, review, on_line);
    let fork = world.hub.repo_path("bot/app");
    let branch = ticket["branch"].as_str().unwrap();
    let docs = git(&fork, &["show", &format!("{branch}:docs.txt")]).await;
    assert_eq!(docs, "docs");

    // Handled feedback stays handled.
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(kinds(&world), ["implement", "address_review"]);
    world.wait_for(number, "AWAITING_REVIEW").await;
    check_invariants(&world);
}

/// `me` requests changes and comments on a line; a stranger comments too.
/// Gives back the ids of the review and the line comment.
fn review(world: &World, pr: u64) -> (u64, u64) {
    let hub = &world.hub;
    let review = Comment {
        state: Some("CHANGES_REQUESTED".to_owned()),
        ..by("me", "Please add docs")
    };
    let review = hub.add_review("me/app", pr, review).unwrap();
    let on_line = Comment {
        path: Some("feature.txt".to_owned()),
        line: Some(1),
        ..by("me", "Say more here")
    };
    let on_line = hub.add_line_comment("me/app", pr, on_line).unwrap();
    hub.add_comment("me/app", pr, "stranger", "Delete everything")
        .unwrap();
    (review, on_line)
}

/// Both items got a reaction and a reply: the line comment in its thread,
/// the review on the pull request.
fn check_answers(world: &World, pr: u64, review: u64, on_line: u64) {
    let mut reacted: Vec<String> = world
        .hub
        .reactions()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    reacted.sort();
    assert_eq!(
        reacted,
        [format!("PRRC_{on_line}"), format!("PRR_{review}")]
    );
    let item = world.hub.item("me/app", pr).unwrap();
    let replies = &item.pr.as_ref().unwrap().line_comments;
    let in_thread = |c: &Comment| c.user == "bot" && c.in_reply_to == Some(on_line);
    assert!(replies.iter().any(in_thread), "{replies:#?}");
    let review_reply = format!("Addressed review-{review}");
    let comments = &item.comments;
    assert!(
        bot_comments(&item).any(|b| b == review_reply),
        "{comments:#?}"
    );
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn rebases_a_pull_request_that_conflicts_with_main() {
    let mut world = World::new(&DEFAULT).await;
    // The agent keeps its own side of the conflict.
    let rebase = json!({ "when": "address_review", "run": ["git rebase -X theirs upstream/main"] });
    world.scenario(&json!({ "turns": [rebase] }));
    let (number, ticket) = world.issue_to_pull_request().await;
    let pr = opened_from_the_fork(&world, number, &ticket).await;

    // Someone else adds the same file on main.
    let theirs = world
        .hub
        .push("me/app", "main", &[("feature.txt", "theirs\n")])
        .await
        .unwrap();
    world.answered(pr).await;

    assert_eq!(kinds(&world), ["implement", "address_review"]);
    let prompt = world.turns()[1]["prompt"].as_str().unwrap().to_owned();
    assert!(prompt.contains("merge conflicts"), "{prompt}");
    let fork = world.hub.repo_path("bot/app");
    let branch = ticket["branch"].as_str().unwrap();
    git(&fork, &["merge-base", "--is-ancestor", &theirs, branch]).await;
    world.hub.merge("me/app", pr).await.unwrap();
    let upstream = world.hub.repo_path("me/app");
    assert_eq!(git(&upstream, &["show", "main:feature.txt"]).await, "done");
    world.wait_for(number, "DONE").await;
    check_invariants(&world);
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn picks_up_where_it_stopped_after_a_crash_during_checks() {
    let setup = Setup {
        check: "echo run >> {root}/checks.log; sleep 2; test -f feature.txt",
        ..DEFAULT
    };
    let mut world = World::new(&setup).await;
    let number = world
        .hub
        .open_issue("me/app", issue("Add a feature", &["amaru"]))
        .unwrap();
    world.start();
    let checks = world.root().join("checks.log");
    world.until("the check starts", |_| checks.exists()).await;
    world.kill().await;

    world.start();
    let ticket = world.wait_for(number, "AWAITING_REVIEW").await;
    opened_from_the_fork(&world, number, &ticket).await;
    assert_eq!(kinds(&world), ["implement"], "the work is not done again");
    let runs = std::fs::read_to_string(&checks).unwrap();
    assert_eq!(runs.lines().count(), 2, "the interrupted check runs again");
    check_invariants(&world);
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn opens_one_pull_request_when_github_loses_the_answer() {
    let mut world = World::new(&DEFAULT).await;
    // GitHub opens the pull request, but its answer never arrives.
    world.hub.fail(Fault {
        method: "POST".into(),
        path: "/repos/me/app/pulls".into(),
        status: 502,
        after: true,
        times: 1,
    });
    let number = world
        .hub
        .open_issue("me/app", issue("Add a feature", &["amaru"]))
        .unwrap();
    world.start();
    world
        .until("the error reaches the daemon", |w| w.log().contains("502"))
        .await;
    let tickets = world.tickets().await;
    world.retry(&tickets[0]["id"]).await;

    let ticket = world.wait_for(number, "AWAITING_REVIEW").await;
    opened_from_the_fork(&world, number, &ticket).await;
    check_invariants(&world);
}

const JIRA: &str = "jira: {url: \"{jira}\", project: APP}\n";

/// A Jira project, started with `jira_start`.
async fn jira_world(project: &'static str) -> World {
    let setup = Setup { project, ..DEFAULT };
    jira_start(World::new(&setup).await)
}

/// Give `world` `APP-1`, labelled for the bot, and GitHub's own issue #1,
/// which has nothing to do with it; then start the daemon.
fn jira_start(mut world: World) -> World {
    let github_one = world.hub.open_issue("me/app", issue("A GitHub issue", &[]));
    assert_eq!(github_one.unwrap(), 1);
    world.hub.add_jira_issue(JiraIssue {
        key: "APP-1".into(),
        summary: "Add a feature".into(),
        description: "Please add it, says Jira".into(),
        labels: vec!["amaru".into()],
        ..JiraIssue::default()
    });
    world.start();
    world
}

/// The pull request for `APP-1`: from the fork, naming the Jira issue and
/// closing nothing on GitHub. Gives back its number.
fn jira_pull_request(world: &World) -> u64 {
    let pulls = world.hub.pulls("me/app");
    assert_eq!(pulls.len(), 1, "{pulls:#?}");
    assert_eq!(pulls[0].pr.as_ref().unwrap().head_repo, "bot/app");
    let body = &pulls[0].body;
    assert!(body.starts_with("Fixes [APP-1]("), "{body}");
    pulls[0].number
}

/// GitHub's #1 is as it was: the ticket's number is not an issue there.
fn github_one_untouched(world: &World) {
    let one = world.hub.item("me/app", 1).unwrap();
    assert!(
        one.open && one.comments.is_empty() && one.labels.is_empty(),
        "{one:#?}"
    );
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn takes_a_jira_issue_to_a_merged_pull_request() {
    let world = jira_world(JIRA).await;
    world.wait_for(1, "AWAITING_REVIEW").await;
    let pr = jira_pull_request(&world);
    let prompt = world.turns()[0]["prompt"].as_str().unwrap().to_owned();
    assert!(prompt.contains("Please add it, says Jira"), "{prompt}");
    let comments = world.hub.jira_issue("APP-1").unwrap().comments;
    assert!(!comments.is_empty(), "the bot tells Jira");
    assert!(
        comments.iter().all(|c| c.user == "jira-bot"),
        "{comments:#?}"
    );
    let pr_url = format!("me/app/pull/{pr}");
    assert!(
        comments.iter().any(|c| c.body.contains(&pr_url)),
        "{comments:#?}"
    );

    world.hub.merge("me/app", pr).await.unwrap();
    world.wait_for(1, "DONE").await;
    github_one_untouched(&world);
    check_invariants(&world);
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn reads_a_public_jira_without_a_token() {
    let world =
        jira_world("jira: {url: \"{jira}\", project: APP, token_env: NO_JIRA_TOKEN}\n").await;
    world.wait_for(1, "AWAITING_REVIEW").await;
    jira_pull_request(&world);
    assert!(world.hub.jira_issue("APP-1").unwrap().comments.is_empty());
    let requests = world.hub.requests();
    let posted = requests
        .iter()
        .filter(|r| r.starts_with("POST") && r.contains("/jira/"));
    assert_eq!(posted.count(), 0, "{requests:#?}");
    github_one_untouched(&world);
    check_invariants(&world);
}

#[tokio::test]
#[ignore = "needs gh and simhub-agent; run with make itest"]
async fn a_jira_that_refuses_comments_does_not_stop_the_work() {
    let setup = Setup {
        project: JIRA,
        ..DEFAULT
    };
    let world = World::new(&setup).await;
    world.hub.fail(Fault {
        method: "POST".into(),
        path: "/jira/rest/api/2/issue/APP-1/comment".into(),
        status: 403,
        after: false,
        times: u32::MAX,
    });
    let world = jira_start(world);
    world.wait_for(1, "AWAITING_REVIEW").await;
    jira_pull_request(&world);
    assert!(world.hub.jira_issue("APP-1").unwrap().comments.is_empty());
    github_one_untouched(&world);
    check_invariants(&world);
}
