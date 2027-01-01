use super::super::tests::{open, scheduler, settle};
use super::super::{Intake, Scheduler};
use super::*;
use crate::{
    forge::{CiRun, CiStatus, FailedJob},
    testing::Fake,
    workflow::{
        builtin,
        model::{NodeKind, SystemAction},
        records::{Item, Mapping, WorkflowSpec},
    },
};
use std::sync::Arc;

const NIGHTLY: u64 = 7;

fn build(id: u64, attempt: u64, result: BuildResult) -> Build {
    let status = match result {
        BuildResult::Open => CiStatus::Running,
        _ => CiStatus::Completed,
    };
    Build {
        workflow: NIGHTLY,
        name: "Nightly".into(),
        id,
        run: CiRun { status, attempt },
        result,
        commit: "abc123".into(),
        url: format!("https://github.com/me/app/actions/runs/{id}"),
        created_at: Utc::now().to_rfc3339(),
    }
}

fn job(log: Result<&str, &str>) -> FailedJob {
    FailedJob {
        name: "clippy".into(),
        url: "the job".into(),
        log: log.map(Into::into).map_err(Into::into),
    }
}

fn newest(fake: &Fake, build: Build) {
    fake.forge.state().builds = vec![build];
}

async fn watching() -> (Fake, Arc<Scheduler>) {
    let intake = "intake: {labels: [amaru], broken_builds: true}\n";
    let fake = Fake::with_project("", intake).await;
    let scheduler = scheduler(&fake, Intake::Autonomous);
    (fake, scheduler)
}

fn opened(fake: &Fake) -> Vec<u64> {
    fake.forge.state().issues_opened.clone()
}

/// The tickets about builds, oldest first.
fn tickets(fake: &Fake) -> Vec<Ticket> {
    let mut all = fake.svc.store.recent(50).unwrap();
    all.retain(|t| t.kind == Kind::Build);
    all.sort_by_key(|t| t.id);
    all
}

fn state(fake: &Fake) -> State {
    tickets(fake).last().unwrap().state
}

/// Have `workflow` run the failed builds.
fn assign(fake: &Fake, workflow: &str) {
    let project = &fake.svc.settings.projects[0];
    let row = Mapping {
        item: Item::BrokenBuild,
        label: "nightly".into(),
        workflow_id: workflow.into(),
    };
    fake.svc.store.assign(project, &[row]).unwrap();
}

/// A copy of Report build that puts `label` on its issue.
fn labelling(fake: &Fake, label: &str) -> String {
    let mut graph = builtin::report_build_graph();
    for node in &mut graph.nodes {
        if let NodeKind::System(s) = &mut node.kind
            && s.action == SystemAction::ReportBuild
        {
            s.labels = vec![label.into()];
        }
    }
    let spec = WorkflowSpec {
        name: "Ours".into(),
        ..WorkflowSpec::default()
    };
    let store = &fake.svc.store;
    let flow = store.create_workflow("me/app", &spec, &graph).unwrap();
    store.publish(&flow.id, 1).unwrap();
    flow.id
}

#[tokio::test]
async fn a_build_that_passes_the_second_time_ends_its_ticket() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Waiting);
    assert_eq!(fake.forge.state().reruns, [1], "once, then it waits");
    newest(&fake, build(1, 2, BuildResult::Passed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Done);
    assert_eq!(fake.work().merged, 0, "no pull request");
    assert!(opened(&fake).is_empty() && fake.prompts().is_empty());

    // It breaks again before a poll of the builds saw that it passed.
    let repo = "me/app";
    let known = fake.svc.store.broken_builds(repo).unwrap();
    assert!(known[&NIGHTLY].ticket.is_some());
    newest(&fake, build(2, 1, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(tickets(&fake).len(), 2, "a new failure");
}

#[tokio::test]
async fn a_build_that_fails_twice_becomes_a_pull_request_without_an_issue() {
    let (fake, scheduler) = watching().await;
    fake.forge.state().failed_jobs = vec![job(Ok(
        "2026-12-27T07:00:00.0000000Z ##[error]unused import\n",
    ))];
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::AwaitingReview);
    assert!(opened(&fake).is_empty());
    let prompts = fake.prompts().concat();
    assert!(prompts.contains("You are working on failed CI run 1 of me/app"));
    assert!(prompts.contains("```text\n##[error]unused import\n```"));
    assert!(prompts.contains("failed in attempt 2 too"), "{prompts}");
    let pull = fake.forge.state().prs[0].clone();
    assert_eq!(pull.title, "The Nightly workflow fails on main");
    let link = "Fixes [CI run 1](https://github.com/me/app/actions/runs/1)";
    assert!(pull.body.contains(link), "{}", pull.body);
}

#[tokio::test]
async fn only_a_build_after_the_merge_is_a_new_failure() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    // The next push fails too: the same ticket is about it.
    newest(&fake, build(2, 2, BuildResult::Failed));
    settle(&scheduler).await;
    // The build of the merge is newer.
    fake.forge.merge().await;
    settle(&scheduler).await;
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Done);
    assert_eq!(tickets(&fake).len(), 1, "run 2 is older than the merge");
    newest(&fake, build(3, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(tickets(&fake).len(), 2);
}

#[tokio::test]
async fn an_issue_says_why_amaru_cannot_fix_a_build() {
    let (fake, scheduler) = watching().await;
    let flag = fake.dir.path().join("agent/report-blocked");
    std::fs::write(flag, "").unwrap();
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Done);
    assert_eq!(fake.work().merged, 0, "no pull request");
    let number = opened(&fake)[0];
    let issue = fake.forge.lookup(number);
    assert!(issue.body.contains("Amaru could not fix this build"));
    assert!(issue.body.contains("Choose the API"), "{}", issue.body);

    // Nothing else comes of it while the issue is open.
    newest(&fake, build(2, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(tickets(&fake).len(), 1);
    newest(&fake, build(3, 1, BuildResult::Passed));
    settle(&scheduler).await;
    assert!(!fake.forge.lookup(number).open, "it passes again");
}

/// What the agent wrote and what the job logged are both in the issue.
#[tokio::test]
async fn an_issue_about_a_build_holds_no_secret() {
    let (fake, scheduler) = watching().await;
    let secret = "made-up-stored-secret";
    fake.svc.store.set_secret("BUILD_KEY", secret).unwrap();
    let blocked = format!(
        r#"{{"status":"blocked","summary":"Stuck","blocker":{{"kind":"decision","detail":"Agent saw {secret}"}}}}"#
    );
    std::fs::write(fake.dir.path().join("agent/block"), blocked).unwrap();
    fake.forge.state().failed_jobs = vec![job(Ok(&format!(
        "2026-12-27T07:00:00.0000000Z ##[error]job saw {secret}\n"
    )))];
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    let body = fake.forge.lookup(opened(&fake)[0]).body;
    assert!(!body.contains(secret), "{body}");
    for said in [
        "Agent saw [redacted secret]",
        "job saw [redacted secret]",
        "<!-- amaru broken build",
    ] {
        assert!(body.contains(said), "{said}: {body}");
    }
    let events = fake.svc.store.events(tickets(&fake)[0].id, 0).unwrap();
    let noted = events.iter().find(|e| e.kind == "SECRET_REDACTED").unwrap();
    assert_eq!(
        noted.payload,
        serde_json::json!({ "where": "issue", "secrets": ["BUILD_KEY"] })
    );
}

#[tokio::test]
async fn a_report_with_the_intakes_label_is_fixed_by_a_ticket_of_its_own() {
    let (fake, scheduler) = watching().await;
    let ours = labelling(&fake, "amaru");
    assign(&fake, &ours);
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Done);
    let number = opened(&fake)[0];
    assert!(fake.prompts().is_empty(), "no agent works on the report");
    let labels = fake.forge.state().labels.clone();
    assert_eq!(labels, [(number, "amaru".to_owned())]);
    let label = vec!["amaru".to_owned()];
    fake.forge.update_issue(number, |i| i.labels = label);
    fake.forge.state().unlisted.clear();
    settle(&scheduler).await;
    let ticket = open(&fake, number).expect("the intake takes the issue");
    assert_eq!(ticket.state, State::AwaitingReview);
    // A build that passes leaves an issue that somebody works on.
    newest(&fake, build(2, 1, BuildResult::Passed));
    settle(&scheduler).await;
    assert!(fake.forge.lookup(number).open);
}

#[tokio::test]
async fn a_report_can_go_on_with_the_fix() {
    let (fake, scheduler) = watching().await;
    assign(&fake, builtin::REPORT_AND_FIX_BUILD_ID);
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::AwaitingReview);
    let number = opened(&fake)[0];
    let closes = format!("Closes #{number}");
    assert!(fake.forge.state().prs[0].body.contains(&closes));

    let label = vec!["amaru".to_owned()];
    fake.forge.update_issue(number, |i| i.labels = label);
    fake.forge.state().unlisted.clear();
    settle(&scheduler).await;
    assert!(open(&fake, number).is_none(), "the build's ticket has it");
}

#[tokio::test]
async fn an_account_that_cannot_run_jobs_again_goes_on_without() {
    let (fake, scheduler) = watching().await;
    fake.forge.state().rerun_error = Some("Resource not accessible".into());
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::AwaitingReview);
    let prompts = fake.prompts().concat();
    assert!(prompts.contains("did not run a second time"));

    let (fake, scheduler) = watching().await;
    fake.forge.state().pushable_repos = vec!["bot/app".into()];
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::AwaitingReview);
    assert!(fake.forge.state().reruns.is_empty(), "nor does it ask");
}

/// Once a second try is cancelled, the newest run that counts is an older one.
#[tokio::test]
async fn an_older_run_says_nothing_about_a_failure() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(10, 1, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Waiting);
    fake.forge.state().own_builds.insert(10, None);
    newest(&fake, build(9, 1, BuildResult::Passed));
    let flag = fake.dir.path().join("agent/report-blocked");
    std::fs::write(flag, "").unwrap();
    settle(&scheduler).await;
    settle(&scheduler).await;
    let number = opened(&fake)[0];
    assert_eq!(state(&fake), State::Done);
    settle(&scheduler).await;
    assert!(fake.forge.lookup(number).open, "run 9 is from before");
}

/// The run that passed may be cancelled when it runs again, or deleted.
#[tokio::test]
async fn a_failure_from_before_a_pass_gets_no_ticket() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(4, 1, BuildResult::Passed));
    settle(&scheduler).await;
    newest(&fake, build(3, 1, BuildResult::Failed));
    settle(&scheduler).await;
    assert!(tickets(&fake).is_empty());
    newest(&fake, build(4, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(tickets(&fake).len(), 1, "run 4 fails when started again");
}

/// As when `gh` refused to print it: the next poll would fail in the same way.
#[tokio::test]
async fn a_log_that_cannot_be_read_does_not_stop_the_ticket() {
    for first in [Ok("##[error]the disk is full"), Err("refused")] {
        let (fake, scheduler) = watching().await;
        fake.forge.state().failed_jobs = vec![job(first)];
        newest(&fake, build(1, 1, BuildResult::Failed));
        settle(&scheduler).await;
        assert_eq!(state(&fake), State::Waiting);
        fake.forge.state().failed_jobs = vec![job(Err("refused"))];
        newest(&fake, build(1, 2, BuildResult::Failed));
        settle(&scheduler).await;
        settle(&scheduler).await;
        assert_eq!(state(&fake), State::AwaitingReview);
        let body = &tickets(&fake)[0].body;
        assert!(body.contains("### [clippy](the job)"), "{body}");
        assert!(body.contains("It failed in attempt 2 too."), "{body}");
        let known = first.unwrap_or("Its log could not be read.");
        assert!(body.contains(known), "{body}");
    }
}

#[tokio::test]
async fn a_ticket_waits_for_logs_without_a_connection() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    fake.forge.state().logs_outage = Some("no connection");
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Waiting);
    fake.forge.state().failed_jobs = vec![job(Ok("##[error]the disk is full"))];
    fake.forge.state().logs_outage = None;
    settle(&scheduler).await;
    assert_ne!(state(&fake), State::Waiting);
    assert!(tickets(&fake)[0].body.contains("the disk is full"));
}

#[tokio::test]
async fn guidance_ends_a_wait_that_github_cannot_end() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    let id = tickets(&fake)[0].id;
    let guide = crate::actions::guide(&fake.svc, id, "Try another way", "web");
    guide.await.unwrap();
    // This may pass, and the second try still runs.
    fake.forge.state().builds_error = Some((Some(502), "Bad Gateway"));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Waiting);
    fake.forge.state().builds_error = Some((None, "the answer is not JSON"));
    settle(&scheduler).await;
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::AwaitingReview);
    assert!(fake.prompts().concat().contains("Try another way"));
}

/// Newer runs of other CI workflows push the ticket's own off the list.
#[tokio::test]
async fn a_run_off_the_list_still_decides() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    fake.forge.state().builds.clear();
    let own = |result| (1, Some(build(1, 2, result)));
    fake.forge.state().own_builds = [own(BuildResult::Open)].into();
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Waiting);
    fake.forge.state().own_builds = [own(BuildResult::Passed)].into();
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Done);
    assert!(fake.prompts().is_empty());
}

#[tokio::test]
async fn the_agent_gets_the_commit_that_its_logs_are_about() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::Waiting);
    fake.upstream_commit("broken.txt", "broken").await;
    let next = Build {
        commit: "def456".into(),
        ..build(2, 1, BuildResult::Failed)
    };
    newest(&fake, next);
    settle(&scheduler).await;
    assert_eq!(state(&fake), State::AwaitingReview);
    let id = tickets(&fake)[0].id;
    let first = |kind| fake.svc.store.events_of_kind(id, kind).unwrap()[0].id;
    assert!(first("BRANCH_REBASED") < first("AGENT_PROMPT"));
}

/// The number of the ticket is that of the CI run, and names no issue.
#[tokio::test]
async fn a_run_goes_by_the_issue_that_reports_its_build() {
    let (fake, scheduler) = watching().await;
    assign(&fake, builtin::REPORT_AND_FIX_BUILD_ID);
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler).await;
    let number = opened(&fake)[0];
    let ticket = tickets(&fake).remove(0);
    let run = fake.svc.store.runs(&crate::db::RunQuery {
        ticket: Some(ticket.id),
        limit: 1,
        ..Default::default()
    });
    assert_eq!(run.unwrap().0[0].reference, format!("me/app#{number}"));
}

/// Cancelling keeps Amaru off the workflow until it passes once.
#[tokio::test]
async fn a_cancelled_ticket_is_not_claimed_again() {
    let (fake, scheduler) = watching().await;
    newest(&fake, build(1, 1, BuildResult::Failed));
    settle(&scheduler).await;
    let ticket = tickets(&fake)[0].id;
    crate::actions::cancel(&fake.svc, ticket).await.unwrap();
    newest(&fake, build(2, 2, BuildResult::Failed));
    settle(&scheduler).await;
    settle(&scheduler).await;
    assert_eq!(tickets(&fake).len(), 1);
    newest(&fake, build(3, 1, BuildResult::Passed));
    settle(&scheduler).await;
    newest(&fake, build(4, 2, BuildResult::Failed));
    settle(&scheduler).await;
    assert_eq!(tickets(&fake).len(), 2);
}

#[tokio::test]
async fn an_old_failure_gets_no_ticket() {
    let (fake, scheduler) = watching().await;
    let old = Build {
        created_at: "2026-01-01T00:00:00Z".into(),
        ..build(1, 2, BuildResult::Failed)
    };
    newest(&fake, old);
    settle(&scheduler).await;
    assert!(tickets(&fake).is_empty());
}

#[tokio::test]
async fn a_project_without_the_setting_does_not_look() {
    let fake = Fake::new("").await;
    newest(&fake, build(1, 2, BuildResult::Failed));
    settle(&scheduler(&fake, Intake::Autonomous)).await;
    assert_eq!(fake.forge.state().build_reads, 0);
    assert!(tickets(&fake).is_empty());
}
