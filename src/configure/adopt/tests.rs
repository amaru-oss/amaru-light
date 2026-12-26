use super::*;
use crate::{agents::ResourceKind, settings::AgentSettings, settings::DriverKind};
use std::path::Path;

const DAEMON: &str = "poll_interval: 30s\nmax_parallel: 3\nguard: {on_error: allow}\nagents:\n  \
    claude: {driver: claude, command: claude, instructions: rules.md}\n  \
    codex: {driver: codex, command: codex}\nprojects: [demo.yaml]\n";
const PROJECT: &str = "repo: me/demo\nagent: claude\nintake: {labels: [amaru]}\n\
    review: {self: other_agent, reviewer_agent: codex}\n";

struct Install {
    dir: tempfile::TempDir,
    store: Store,
}

impl Install {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("rules.md"), "Be brief.\n").unwrap();
        let store = Store::open(&dir.path().join("data/amaru.db")).unwrap();
        let new = Self { dir, store };
        new.write(DAEMON, PROJECT);
        new
    }

    fn write(&self, daemon: &str, project: &str) {
        std::fs::write(self.path(), daemon).unwrap();
        std::fs::write(self.dir.path().join("demo.yaml"), project).unwrap();
    }

    fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("amaru.yaml")
    }

    /// Start: the settings in effect.
    fn start(&self) -> Settings {
        let mut file = Settings::load(Path::new(&self.path())).unwrap();
        adopt(&self.store, &mut file).unwrap();
        file.compose(&self.store.stored().unwrap())
    }
}

#[test]
fn an_empty_store_takes_all_the_file_declares() {
    let install = Install::new();
    let settings = install.start();
    assert_eq!(settings.sources.problems, Vec::<String>::new());
    assert_eq!(settings.daemon.max_parallel, 3);
    let demo = settings.project("me/demo").unwrap();
    // The project names profiles, made for the runtimes it named.
    assert_eq!(demo.agent, "profile:claude");
    let reviewer = demo.review.reviewer_agent.as_deref();
    assert_eq!(reviewer, Some("profile:codex-reviewer"));
    let profile = install.store.profile("codex-reviewer").unwrap().unwrap();
    assert_eq!(
        (&*profile.runtime, &*profile.role),
        ("codex", "code-reviewer")
    );
    // The instructions are a resource with the file's text.
    let id = settings.agent("claude").unwrap().instructions.clone();
    let rules = install.store.resource(&id.unwrap()).unwrap().unwrap();
    assert_eq!(rules.kind, ResourceKind::Instructions);
    assert_eq!(rules.content.trim(), "Be brief.");
    let warning = deprecation(&settings).unwrap();
    for key in [
        "agents.claude",
        "project me/demo",
        "poll_interval",
        "guard.on_error",
    ] {
        assert!(warning.contains(key), "{warning}");
    }
    // The next start changes nothing, and has nothing to report.
    let before = crate::configure::export(&install.store).unwrap();
    assert_eq!(install.start().sources.problems, Vec::<String>::new());
    assert_eq!(crate::configure::export(&install.store).unwrap(), before);
    assert_eq!(install.store.profiles().unwrap().len(), 2);
}

#[test]
fn the_store_wins_over_a_file_that_differs() {
    let install = Install::new();
    let store = &install.store;
    let mut mine = AgentSettings::bare(DriverKind::Claude, "/opt/claude");
    store.save_runtime("claude", &mine).unwrap();
    let web = "repo: Me/Demo\nagent: claude\nintake: {labels: [web]}\n";
    store
        .save_project(&serde_yaml::from_str(web).unwrap())
        .unwrap();
    let policy = Policy {
        max_parallel: Some(1),
        ..Policy::default()
    };
    store.save_policy(&policy).unwrap();
    let settings = install.start();
    let problems = settings.sources.problems.join("\n");
    for what in ["runtime claude: ", "project me/demo: ", "max_parallel: "] {
        assert!(problems.contains(what), "{problems}");
    }
    assert_eq!(settings.sources.problems.len(), 3, "{problems}");
    mine.instructions = None;
    assert_eq!(settings.agent("claude").unwrap(), &mine);
    assert_eq!(settings.projects.len(), 1);
    assert_eq!(settings.project("me/demo").unwrap().intake.labels, ["web"]);
    assert_eq!(settings.daemon.max_parallel, 1);
    // What the store lacked was taken all the same.
    assert!(settings.agent("codex").is_ok());
    assert_eq!(
        settings.daemon.poll_interval,
        crate::settings::Span::secs(30)
    );
}

#[test]
fn what_was_deleted_after_its_adoption_stays_deleted() {
    let install = Install::new();
    install.start();
    assert!(install.store.delete_project("me/demo").unwrap());
    install.store.delete_profile("codex-reviewer").unwrap();
    assert!(install.store.delete_runtime("codex").unwrap());
    install.store.save_policy(&Policy::default()).unwrap();
    let settings = install.start();
    assert!(settings.projects.is_empty() && settings.agent("codex").is_err());
    assert_eq!(settings.daemon.max_parallel, 2);
    assert_eq!(settings.sources.problems, Vec::<String>::new());
}

/// A profile changed on the page still is the one the file's runtime meant.
#[test]
fn a_changed_profile_is_no_conflict() {
    let install = Install::new();
    install.start();
    let spec = crate::agents::ProfileSpec {
        name: "Claude".into(),
        role: "senior-software-engineer".into(),
        runtime: "claude".into(),
        model: Some("opus".into()),
        ..Default::default()
    };
    install.store.update_profile("claude", &spec).unwrap();
    assert_eq!(install.start().sources.problems, Vec::<String>::new());
}

#[test]
fn an_entry_that_cannot_be_taken_does_not_stop_the_others() {
    let install = Install::new();
    let project = PROJECT.replace("agent: claude\n", "agent: 'profile:gone'\n");
    install.write(DAEMON, &project);
    let settings = install.start();
    let problems = &settings.sources.problems;
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("no agent profile 'gone'"),
        "{problems:?}"
    );
    assert!(settings.projects.is_empty() && settings.agent("claude").is_ok());
    // Once mended, it is taken.
    install.write(DAEMON, PROJECT);
    assert_eq!(install.start().projects.len(), 1);
}
