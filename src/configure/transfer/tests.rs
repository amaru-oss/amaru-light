use super::*;
use crate::testing::Fake;

fn document(dir: &Path, text: &str) -> Result<Document> {
    let path = dir.join("config.yaml");
    std::fs::write(&path, text).unwrap();
    Document::read(&path)
}

/// Services with an empty database.
async fn empty(fake: &Fake) -> (tempfile::TempDir, Services) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("amaru.db")).unwrap();
    let settings = Settings::load(&fake.dir.path().join("daemon.yaml")).unwrap();
    let svc = Services {
        store: Arc::new(store),
        settings: Arc::new(settings),
        ..Services::clone(&fake.svc)
    };
    (dir, svc)
}

/// A daemon with each kind of thing an export holds.
async fn furnished() -> Fake {
    let fake = Fake::new("").await;
    let store = &fake.svc.store;
    let mut runtime = store.runtimes().unwrap().remove("claude").unwrap();
    let id = store.instructions_resource("House rules", "Be brief.\n");
    runtime.instructions = Some(id.unwrap());
    runtime.login = Some(vec!["in".into()]);
    store.save_runtime("claude", &runtime).unwrap();
    store.set_secret("GH_TOKEN", "s3cr3t").unwrap();
    let policy = Policy {
        max_parallel: Some(3),
        ..Policy::default()
    };
    store.save_policy(&policy).unwrap();
    let project = "repo: me/web\nagent: claude\nintake: {labels: [a]}\nplan: 'on'\n\
        review: {self: other_agent, reviewer_agent: other, reviewers: [me]}\n";
    let project = serde_yaml::from_str(project).unwrap();
    store.save_project(&project).unwrap();
    fake
}

#[tokio::test]
async fn an_export_applied_elsewhere_exports_the_same() {
    let fake = furnished().await;
    let text = export(&fake.svc.store).unwrap();
    for secret in ["s3cr3t", "made-up-token"] {
        assert!(!text.contains(secret), "{text}");
    }
    let (dir, other) = empty(&fake).await;
    let documents = [document(dir.path(), &text).unwrap()];
    let applied = apply(&other, &documents, false).unwrap();
    assert!(applied.changes.contains(&"+ project me/web".to_owned()));
    // The values of variables stay behind; the person is told which.
    assert_eq!(
        applied.warnings,
        ["runtime other: set the value of FAKE_AGENT, GH_TOKEN on the web page"]
    );
    let mut there = other.store.stored().unwrap();
    let mut here = fake.svc.store.stored().unwrap();
    assert!(there.runtimes["other"].env.is_empty());
    for stored in [&mut there, &mut here] {
        stored.runtimes.get_mut("other").unwrap().env.clear();
    }
    assert_eq!(there.runtimes, here.runtimes);
    assert_eq!(there.policy, here.policy);
    let json = |p| serde_json::to_value(p).unwrap();
    assert_eq!(json(there.projects), json(here.projects));
    let rules = other.store.instructions(&there.runtimes["claude"]).unwrap();
    assert_eq!(rules.unwrap().trim(), "Be brief.");
    // Where it came from, there is nothing to change.
    let again = apply(&fake.svc, &documents, false).unwrap();
    assert_eq!(again, Applied::default());
}

#[tokio::test]
async fn a_dry_run_lists_the_changes_and_keeps_none() {
    let fake = furnished().await;
    let store = &fake.svc.store;
    let text = export(store).unwrap();
    let changed = text.replace("max_parallel: 3", "max_parallel: 4");
    let changed = changed
        .replace("  plan: on\n", "  plan: off\n")
        .replace("plan: 'on'", "plan: 'off'");
    let document = document(fake.dir.path(), &changed).unwrap();
    let applied = apply(&fake.svc, std::slice::from_ref(&document), true).unwrap();
    assert_eq!(
        applied.changes,
        [
            "~ project me/web: plan: \"on\" -> \"off\"",
            "~ policy: max_parallel: 3 -> 4"
        ]
    );
    assert_eq!(export(store).unwrap(), text);
    let kept = apply(&fake.svc, &[document], false).unwrap();
    assert_eq!(kept, applied);
    assert_eq!(store.policy().unwrap().max_parallel, Some(4));
}

/// Documents that do not apply, and what the error names.
const REFUSED: [(&str, &str); 7] = [
    (
        "policy: {max_parallel: 1}\nprojects: [{repo: me/x, agent: ghost, intake: {labels: [a]}}]\n",
        "ghost",
    ),
    ("policy: {max_parallel: 9}\n", "max_parallel"),
    (
        "policy: {max_parallel: 1}\nprojects: [{repo: me/x, agent: claude}]\n",
        "intake",
    ),
    (
        "runtimes: {Bad Name: {driver: claude, command: c}}\n",
        "runtime name",
    ),
    (
        "profiles: {x: {name: X, role: nobody, runtime: claude}}\n",
        "role nobody",
    ),
    (
        "profiles: {x: {name: X, role: code-reviewer, runtime: claude, account: work}}\n",
        "account work",
    ),
    (
        "projects: [{repo: me/x, agent: claude, own_accounts_only: true, intake: {labels: [a]}}]\n",
        "takes only accounts",
    ),
];

#[tokio::test]
async fn an_apply_keeps_all_or_nothing_and_deletes_nothing() {
    let fake = furnished().await;
    let store = &fake.svc.store;
    let before = export(store).unwrap();
    let dir = fake.dir.path();
    for (text, why) in REFUSED {
        let error = apply(&fake.svc, &[document(dir, text).unwrap()], false).unwrap_err();
        assert!(format!("{error:#}").contains(why), "{why}: {error:#}");
        assert_eq!(export(store).unwrap(), before, "{why}");
    }
    // A project file alone; the others stay.
    let project = "repo: me/new\nagent: other\nintake: {labels: [a]}\n";
    apply(&fake.svc, &[document(dir, project).unwrap()], false).unwrap();
    assert_eq!(store.projects().unwrap().len(), 3);
    // A typo is an error.
    assert!(document(dir, "runtime: {}\n").is_err());
}

/// A daemon file of an earlier release applies as it is, with the values of
/// its variables; so does its project file.
#[tokio::test]
async fn takes_a_daemon_file_of_an_earlier_release() {
    let fake = Fake::new("").await;
    let (_dir, other) = empty(&fake).await;
    let file = Document::read(&fake.dir.path().join("daemon.yaml")).unwrap();
    apply(&other, &[file], false).unwrap();
    let there = other.store.stored().unwrap();
    let here = fake.svc.store.stored().unwrap();
    assert_eq!(there.runtimes, here.runtimes);
    assert_eq!(there.runtimes["other"].env["GH_TOKEN"], "made-up-token");
    assert_eq!(there.projects.len(), 1);
    assert_eq!(there.policy, here.policy);
}
