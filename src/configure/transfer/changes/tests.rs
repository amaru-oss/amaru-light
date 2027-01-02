use super::*;
use crate::{db::AgentScope, settings::AgentSettings, testing::Fake};

const RUNTIMES: &str = "policy: {max_parallel: 1}\nruntimes:\n  other:\n    driver: claude\n    command: c\n    env: {NAMED: file}\n    instructions: {name: Rules, content: Be brief.}\n";
const PROJECT: &str = "repo: me/web\nagent: claude\nmax_fix_rounds: 3\nintake: {labels: [a]}\n";

/// A daemon whose image brings `RUNTIMES` and `PROJECT`, started once.
async fn started() -> Fake {
    let fake = Fake::new("").await;
    start(&fake, RUNTIMES, PROJECT);
    fake
}

fn start(fake: &Fake, runtimes: &str, project: &str) -> Applied {
    let read = |text: &str| {
        let path = fake.dir.path().join("image.yaml");
        std::fs::write(&path, text).unwrap();
        Document::read(&path).unwrap()
    };
    apply_changes(&fake.svc, &[read(runtimes), read(project)], false).unwrap()
}

fn runtime(fake: &Fake) -> AgentSettings {
    fake.svc.store.runtimes().unwrap().remove("other").unwrap()
}

/// What a person sets on the web page.
fn change_on_the_page(fake: &Fake) {
    let store = &fake.svc.store;
    let mut project = store.project("me/web").unwrap().unwrap();
    project.agent = "other".into();
    project.max_fix_rounds = 7;
    project.intake.broken_builds = true;
    project.review.fix_ci = false;
    store.save_project(&project).unwrap();
    let mut runtime = runtime(fake);
    runtime.env.insert("TOKEN".into(), "page".into());
    store.save_runtime("other", &runtime).unwrap();
    let mut policy = store.policy().unwrap();
    policy.max_parallel = Some(2);
    store.save_policy(&policy).unwrap();
}

#[tokio::test]
async fn a_change_on_the_page_survives_a_start() {
    let fake = started().await;
    change_on_the_page(&fake);
    let store = &fake.svc.store;
    let agent = store.project("me/web").unwrap().unwrap().agent;
    assert_eq!(store.runtime_of(&agent).unwrap().as_deref(), Some("other"));
    for _ in 0..2 {
        assert_eq!(start(&fake, RUNTIMES, PROJECT), Applied::default());
        let project = store.project("me/web").unwrap().unwrap();
        assert_eq!((project.agent, project.max_fix_rounds), (agent.clone(), 7));
        assert!(project.intake.broken_builds && !project.review.fix_ci);
        assert_eq!(runtime(&fake).env["TOKEN"], "page");
        assert_eq!(store.policy().unwrap().max_parallel, Some(2));
    }
}

#[tokio::test]
async fn a_setting_changed_in_the_file_is_taken_and_the_others_stay() {
    let fake = started().await;
    change_on_the_page(&fake);
    let store = &fake.svc.store;
    let agent = store.project("me/web").unwrap().unwrap().agent;
    let runtimes = RUNTIMES
        .replace("NAMED: file", "NAMED: new")
        .replace("Be brief", "Be kind")
        .replace("max_parallel: 1", "max_parallel: 3");
    let rounds = PROJECT.replace("rounds: 3", "rounds: 4");
    start(&fake, &runtimes, &rounds);
    let project = store.project("me/web").unwrap().unwrap();
    assert_eq!((project.agent, project.max_fix_rounds), (agent, 4));
    let now = runtime(&fake);
    assert_eq!((&*now.env["NAMED"], &*now.env["TOKEN"]), ("new", "page"));
    assert_eq!(store.instructions(&now).unwrap().unwrap(), "Be kind.");
    assert_eq!(store.policy().unwrap().max_parallel, Some(3));
}

/// Also over one chosen on the page: the image asks for it now.
#[tokio::test]
async fn an_agent_changed_in_the_file_is_the_one_new_tickets_get() {
    let fake = started().await;
    let store = &fake.svc.store;
    let scope = AgentScope::Project("me/web".into());
    store.choose_agent(&scope, Some("claude")).unwrap();
    start(&fake, RUNTIMES, PROJECT);
    assert!(store.chosen_agent(&scope).unwrap().is_some());
    start(
        &fake,
        RUNTIMES,
        &PROJECT.replace("agent: claude", "agent: other"),
    );
    assert_eq!(store.chosen_agent(&scope).unwrap(), None);
    let agent = store.project("me/web").unwrap().unwrap().agent;
    assert_eq!(store.runtime_of(&agent).unwrap().as_deref(), Some("other"));
}

#[tokio::test]
async fn a_deleted_project_comes_back_only_when_the_file_changes() {
    let fake = started().await;
    let store = &fake.svc.store;
    store.delete_project("me/web").unwrap();
    start(&fake, RUNTIMES, PROJECT);
    assert!(store.project("me/web").unwrap().is_none());
    start(&fake, RUNTIMES, &PROJECT.replace("rounds: 3", "rounds: 4"));
    assert!(store.project("me/web").unwrap().is_some());
}

/// A start must not fail on a mix that no file holds.
#[tokio::test]
async fn files_win_in_full_when_the_mix_does_not_hold() {
    let fake = started().await;
    let store = &fake.svc.store;
    // The page turns the labels off and takes an assignee's issues; the file
    // then does the reverse of what the page relies on.
    let with = |intake: &str| PROJECT.replace("{labels: [a]}", intake);
    start(&fake, RUNTIMES, &with("{labels: [a], assignee: bot}"));
    let mut project = store.project("me/web").unwrap().unwrap();
    project.intake.labels.clear();
    store.save_project(&project).unwrap();
    let applied = start(&fake, RUNTIMES, &with("{labels: [a]}"));
    assert_eq!(applied.warnings.len(), 1, "{applied:?}");
    let project = store.project("me/web").unwrap().unwrap();
    assert_eq!(project.intake.labels, ["a"]);
}

/// A section a project leaves out of its JSON while it is at its defaults.
#[tokio::test]
async fn a_section_the_file_starts_to_name_is_taken_setting_by_setting() {
    let fake = started().await;
    let store = &fake.svc.store;
    let mut project = store.project("me/web").unwrap().unwrap();
    project.pr_review.enabled = true;
    project.pr_review.labels = vec!["review".into()];
    project.attribution.co_authors = serde_json::from_value(json!(["me"])).unwrap();
    store.save_project(&project).unwrap();
    let named = format!("{PROJECT}pr_review: {{max_rounds: 2}}\neffort: {{escalate: true}}\n");
    for (file, escalate) in [(&*named, true), (PROJECT, false)] {
        let applied = start(&fake, RUNTIMES, file);
        assert!(applied.warnings.is_empty(), "{applied:?}");
        let project = store.project("me/web").unwrap().unwrap();
        assert!(project.pr_review.enabled);
        assert_eq!(project.pr_review.labels, ["review"]);
        assert_eq!(project.attribution.co_authors.len(), 1);
        assert_eq!(project.effort.escalate, escalate);
    }
}

#[tokio::test]
async fn the_last_of_two_files_that_name_a_setting_wins_at_every_start() {
    let fake = started().await;
    let store = &fake.svc.store;
    let dir = fake.dir.path();
    let files = [("a.yaml", 2), ("b.yaml", 3)].map(|(name, max)| {
        let text = format!("policy: {{max_parallel: {max}}}\n");
        std::fs::write(dir.join(name), text).unwrap();
        Document::read(&dir.join(name)).unwrap()
    });
    for _ in 0..2 {
        apply_changes(&fake.svc, &files, false).unwrap();
        assert_eq!(store.policy().unwrap().max_parallel, Some(3));
    }
}

#[tokio::test]
async fn another_driver_gets_no_arguments_of_the_old_one() {
    let fake = started().await;
    let mut old = runtime(&fake);
    old.args = vec!["--only-claude".into()];
    old.env.insert("TOKEN".into(), "page".into());
    fake.svc.store.save_runtime("other", &old).unwrap();
    start(
        &fake,
        &RUNTIMES.replace("driver: claude", "driver: codex"),
        PROJECT,
    );
    let now = runtime(&fake);
    assert!(now.args.is_empty(), "{:?}", now.args);
    assert_eq!(now.env["TOKEN"], "page");
}

#[tokio::test]
async fn a_variable_without_a_value_is_told_at_every_start() {
    let fake = started().await;
    let file = RUNTIMES.replace("NAMED: file", "UNSET: null");
    for _ in 0..2 {
        let applied = start(&fake, &file, PROJECT);
        let warning = "runtime other: set the value of UNSET on the web page";
        assert_eq!(applied.warnings, [warning]);
    }
}
