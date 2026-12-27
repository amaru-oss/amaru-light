use super::*;
use crate::{
    agents::ResourceKind, lifecycle::Services, settings::AgentSettings, settings::DriverKind,
    testing::Fake,
};
use std::{path::Path, sync::Arc};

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

    /// The services of a daemon on this database, with `settings`.
    fn services(&self, fake: &Fake, settings: Settings) -> Services {
        let store = Store::open(&self.dir.path().join("data/amaru.db")).unwrap();
        Services {
            store: Arc::new(store),
            settings: Arc::new(settings),
            ..Services::clone(&fake.svc)
        }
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

/// Copies of what the file declares, stored from the web page of the earlier
/// release: it ignored them.
fn store_other_copies(store: &Store) {
    let other = AgentSettings::bare(DriverKind::Claude, "/opt/claude");
    store.save_runtime("claude", &other).unwrap();
    let web = "repo: Me/Demo\nagent: claude\nintake: {labels: [web]}\nmax_fix_rounds: 7\n";
    let web = serde_yaml::from_str(web).unwrap();
    store.save_project(&web).unwrap();
    let policy = Policy {
        max_parallel: Some(1),
        guard_enabled: Some(false),
        ..Policy::default()
    };
    store.save_policy(&policy).unwrap();
}

/// The upgrade changes nothing that was in force, above all not the guard.
#[test]
fn the_file_wins_over_an_older_copy_the_first_time() {
    let install = Install::new();
    let daemon = DAEMON.replace("on_error: allow", "on_error: allow, enabled: true");
    install.write(&daemon, PROJECT);
    store_other_copies(&install.store);
    let settings = install.start();
    assert!(settings.daemon.guard.enabled);
    assert_eq!(settings.daemon.max_parallel, 3);
    assert_eq!(settings.agent("claude").unwrap().command, "claude");
    assert_eq!(settings.projects.len(), 1);
    let demo = settings.project("me/demo").unwrap();
    assert_eq!((&*demo.intake.labels[0], demo.max_fix_rounds), ("amaru", 3));
    let problems = &settings.sources.problems;
    let replaced = [
        "agents.claude",
        "project me/demo",
        "max_parallel",
        "guard.enabled",
    ];
    for what in replaced {
        let said = |p: &String| p.starts_with(&format!("{what}: ")) && p.contains("replaced");
        assert!(problems.iter().any(said), "{what}: {problems:?}");
    }
    assert_eq!(problems.len(), replaced.len(), "{problems:?}");
    // It is said once: the next start has nothing to replace.
    assert_eq!(install.start().sources.problems, Vec::<String>::new());
}

/// A project of the web page that named a changed profile of the runtime: the
/// file named the runtime as it is.
#[test]
fn a_file_that_names_a_runtime_does_not_get_a_changed_profile_of_it() {
    let install = Install::new();
    let store = &install.store;
    store_other_copies(store);
    let spec = crate::agents::ProfileSpec {
        name: "Mine".into(),
        role: "senior-software-engineer".into(),
        runtime: "claude".into(),
        model: Some("opus".into()),
        ..Default::default()
    };
    let mine = store.create_profile(&spec).unwrap().key;
    let web = PROJECT.replace("agent: claude\n", &format!("agent: '{mine}'\n"));
    let web = web.replace(
        "reviewer_agent: codex",
        &format!("reviewer_agent: '{mine}'"),
    );
    store
        .save_project(&serde_yaml::from_str(&web).unwrap())
        .unwrap();
    let agent = install.start().project("me/demo").unwrap().agent.clone();
    assert_ne!(agent, mine);
    let profile = store.profile(agent.strip_prefix("profile:").unwrap());
    assert_eq!(profile.unwrap().unwrap().model, None);
}

#[test]
fn the_store_wins_over_the_file_once_it_took_the_entries() {
    let install = Install::new();
    install.start();
    store_other_copies(&install.store);
    let settings = install.start();
    let problems = settings.sources.problems.join("\n");
    for what in ["agents.claude: ", "project me/demo: ", "max_parallel: "] {
        assert!(problems.contains(what), "{problems}");
    }
    assert_eq!(settings.sources.problems.len(), 3, "{problems}");
    assert_eq!(settings.agent("claude").unwrap().command, "/opt/claude");
    assert_eq!(settings.projects.len(), 1);
    assert_eq!(settings.project("me/demo").unwrap().intake.labels, ["web"]);
    assert_eq!(settings.daemon.max_parallel, 1);
}

/// The warning asks to remove the keys, in any order.
#[test]
fn the_runtimes_may_go_from_the_file_before_the_projects() {
    let install = Install::new();
    install.start();
    install.write("projects: [demo.yaml]\n", PROJECT);
    let settings = install.start();
    assert_eq!(settings.sources.problems, Vec::<String>::new());
    assert_eq!(settings.sources.declared, ["project me/demo"]);
    assert!(settings.agent("claude").is_ok() && settings.project("me/demo").is_some());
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
    // Nobody is told to remove the only copy.
    let warning = deprecation(&settings).unwrap();
    assert!(warning.contains("agents.claude") && !warning.contains("me/demo"));
    // Nor is a project stored whose reviewer is nowhere.
    let ghost = format!("{PROJECT}pr_review: {{agents: [ghost]}}\n");
    install.write(DAEMON, &ghost);
    let settings = install.start();
    let problems = &settings.sources.problems;
    assert!(problems[0].contains("ghost"), "{problems:?}");
    assert!(install.store.projects().unwrap().is_empty());
    // Once mended, it is taken.
    install.write(DAEMON, PROJECT);
    assert_eq!(install.start().projects.len(), 1);
}

/// The file did not limit the names of runtimes.
#[tokio::test]
async fn a_runtime_whose_name_is_no_longer_allowed_can_be_changed_and_renamed() {
    let install = Install::new();
    let named = |text: &str| {
        text.replace("claude: {", "claude.max: {")
            .replace("agent: claude\n", "agent: claude.max\n")
    };
    install.write(&named(DAEMON), &named(PROJECT));
    let settings = install.start();
    let problems = &settings.sources.problems;
    assert_eq!(problems.len(), 1, "{problems:?}");
    let advice = "agents.claude.max: rename this runtime on the web page: ";
    assert!(problems[0].starts_with(advice), "{problems:?}");
    // It was taken, and works.
    let mut runtime = settings.agent("claude.max").unwrap().clone();
    let agent = settings.project("me/demo").unwrap().agent.clone();
    let runs_on = || install.store.runtime_of(&agent).unwrap().unwrap();
    assert_eq!(runs_on(), "claude.max");

    let fake = Fake::new("").await;
    let svc = install.services(&fake, settings);
    runtime.args = vec!["--verbose".into()];
    crate::configure::save_runtime(&svc, "claude.max", &runtime, false).unwrap();
    let stored = install.store.runtimes().unwrap();
    assert_eq!(stored["claude.max"].args, ["--verbose"]);
    // A new runtime still may not have such a name.
    assert!(crate::configure::save_runtime(&svc, "claude.pro", &runtime, true).is_err());

    // The advice works, and is not given again.
    crate::configure::rename_runtime(&svc, "claude.max", "claude-max").unwrap();
    assert_eq!(runs_on(), "claude-max");
    let problems = install.start().sources.problems;
    assert!(
        !problems.iter().any(|p| p.contains("rename")),
        "{problems:?}"
    );
}
