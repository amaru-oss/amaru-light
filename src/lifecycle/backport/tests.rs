use crate::{
    actions::{Claimed, backport, guide},
    lifecycle::BLOCKED_LABEL,
    testing::{Fake, Merge},
    ticket::{Goal, State, Ticket},
};

const PULL: u64 = 300;

/// A project with a maintenance branch, `3.x`, that lacks what is new on `main`.
async fn maintained() -> Fake {
    let fake = Fake::new("").await;
    fake.upstream_git(&["branch", "3.x", "main"]).await.unwrap();
    fake.upstream_commit("new-on-main.txt", "x").await;
    fake
}

/// The pull request of two commits, merged as `how` says.
async fn merged(fake: &Fake, how: Merge) {
    fake.push_pull(PULL, "parser.txt", "first").await;
    fake.push_pull(PULL, "parser.txt", "second").await;
    fake.merge_pull(PULL, how, &[]).await;
}

async fn claim(fake: &Fake, onto: &str) -> Ticket {
    let reference = format!("me/app#{PULL}");
    let claims = backport(&fake.svc, &reference, &[onto.to_owned()]).await;
    let Claimed::Queued(ticket) = claims.unwrap().remove(0) else {
        unreachable!("it has a ticket already");
    };
    *ticket
}

async fn on_branch(ticket: &Ticket, args: &[&str]) -> String {
    let worktree = ticket.worktree.as_ref().unwrap();
    crate::process::capture("git", args, worktree, std::time::Duration::from_secs(60))
        .await
        .unwrap()
}

/// The files that the ticket's branch changes on `3.x`.
async fn changed(ticket: &Ticket) -> String {
    let args = ["diff", "--name-only", "upstream/3.x...HEAD"];
    on_branch(ticket, &args).await.trim().to_owned()
}

/// What people see of a backport to `3.x`.
fn opened_for_3x(fake: &Fake) {
    let state = fake.forge.state();
    let pr = &state.prs[0];
    assert_eq!(
        (pr.base.as_str(), pr.title.as_str()),
        ("3.x", "[3.x] Add a parser")
    );
    assert!(pr.body.contains("Backport of #300 to `3.x`"), "{}", pr.body);
    assert!(!pr.body.contains("Closes"), "{}", pr.body);
    let comments = format!("{:?}", state.comments);
    assert!(comments.contains("to backport this to `3.x`"), "{comments}");
    assert_eq!(
        state.labels.len(),
        0,
        "the merged pull request keeps its labels"
    );
}

#[tokio::test]
async fn a_change_that_applies_needs_no_agent() {
    for (how, commits) in [(Merge::Commit, 2), (Merge::Squash, 1), (Merge::Rebase, 2)] {
        let fake = maintained().await;
        merged(&fake, how).await;
        // What merged since is not part of it.
        fake.upstream_commit("later.txt", "x").await;
        let ticket = claim(&fake, "3.x").await;
        assert_eq!(
            (ticket.goal(), ticket.state),
            (Goal::Backport, State::Queued)
        );
        let ticket = fake.drive(ticket).await;
        assert_eq!(ticket.state, State::AwaitingReview, "{how:?}: {ticket:?}");
        assert_eq!(fake.prompts(), [""; 0], "{how:?}");
        assert_eq!(changed(&ticket).await, "parser.txt", "{how:?}");
        let log = on_branch(&ticket, &["log", "--format=%b", "upstream/3.x..HEAD"]).await;
        let picked = log.matches("cherry picked from commit").count();
        assert_eq!(picked, commits, "{how:?}: {log}");
        let text = on_branch(&ticket, &["show", "HEAD:parser.txt"]).await;
        assert_eq!(text.trim(), "second");
        opened_for_3x(&fake);
        fake.agrees(&ticket);
    }
}

#[tokio::test]
async fn a_change_that_conflicts_goes_to_an_agent_with_what_it_needs() {
    let fake = maintained().await;
    fake.push_commit("3.x", "parser.txt", "older").await;
    merged(&fake, Merge::Commit).await;
    let ticket = fake.drive(claim(&fake, "3.x").await).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{ticket:?}");
    let prompt = fake.prompts().remove(0);
    assert!(
        prompt.contains("You are working on the backport of pull request #300 to `3.x`"),
        "{prompt}"
    );
    assert!(prompt.contains("it conflicts in: parser.txt"), "{prompt}");
    assert!(prompt.contains("git cherry-pick -x "), "{prompt}");
    let context = |name: &str| {
        let path = fake.dir.path().join("agent").join(name);
        std::fs::read_to_string(path).unwrap_or_default()
    };
    assert!(context("source-pr.md").contains("It parses."));
    assert!(context("source-diff.md").contains("+second"));
    let differs = context("branch-differences.md");
    assert!(differs.contains("-older"), "{differs}");
    assert!(!differs.contains("new-on-main"), "only what it touches");
    let text = on_branch(&ticket, &["show", "HEAD:parser.txt"]).await;
    assert_eq!(text.trim(), "adapted");
    assert_eq!(fake.forge.state().prs[0].base, "3.x");
    fake.agrees(&ticket);
}

#[tokio::test]
async fn a_change_that_the_branch_has_ends_the_ticket() {
    let fake = maintained().await;
    merged(&fake, Merge::Squash).await;
    fake.push_commit("3.x", "parser.txt", "second").await;
    let ticket = fake.drive(claim(&fake, "3.x").await).await;
    assert_eq!(ticket.state, State::Done, "{ticket:?}");
    assert_eq!(fake.forge.state().prs.len(), 0);
    assert_eq!(fake.prompts(), [""; 0]);
    fake.agrees(&ticket);
}

#[tokio::test]
async fn a_branch_that_went_away_stops_the_ticket_and_says_which() {
    let fake = maintained().await;
    merged(&fake, Merge::Squash).await;
    let ticket = claim(&fake, "3.x").await;
    fake.upstream_git(&["branch", "-D", "3.x"]).await.unwrap();
    let ticket = fake.drive(ticket).await;
    assert_eq!(ticket.state, State::Blocked, "{ticket:?}");
    let state = fake.forge.state();
    let comments = format!("{:?}", state.comments);
    assert!(comments.contains("has no branch `3.x`"), "{comments}");
    assert!(comments.contains("its backport to `3.x`"), "{comments}");
    let labelled = format!("{:?}", state.labels);
    assert!(!labelled.contains(BLOCKED_LABEL), "{labelled}");
}

#[tokio::test]
async fn an_agent_that_cannot_adapt_it_goes_on_with_guidance() {
    let fake = maintained().await;
    fake.push_commit("3.x", "parser.txt", "older").await;
    merged(&fake, Merge::Rebase).await;
    let block = fake.dir.path().join("agent/block");
    let report = r#"{"contract":2,"outcome":"blocked","summary":"No parser here","blocker":{"kind":"decision","detail":"Is it wanted on 3.x?"}}"#;
    std::fs::write(&block, report).unwrap();
    let ticket = fake.drive(claim(&fake, "3.x").await).await;
    assert_eq!(ticket.state, State::Blocked, "{ticket:?}");
    assert_eq!(fake.forge.state().prs.len(), 0);
    std::fs::remove_file(&block).unwrap();
    guide(&fake.svc, ticket.id, "Yes", "web").await.unwrap();
    let ticket = fake.svc.store.get(ticket.id).unwrap().unwrap();
    let ticket = fake.drive(ticket).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{ticket:?}");
    assert_eq!(fake.forge.state().prs[0].base, "3.x");
}

#[tokio::test]
async fn asking_for_what_cannot_be_done_queues_nothing() {
    let fake = maintained().await;
    let ask = async |branches: &[&str]| {
        let branches: Vec<String> = branches.iter().map(|b| (*b).into()).collect();
        let claims = backport(&fake.svc, &format!("me/app#{PULL}"), &branches).await;
        claims.map(|c| c.len()).map_err(|e| e.to_string())
    };
    assert!(
        ask(&["3.x"])
            .await
            .unwrap_err()
            .contains("not a pull request")
    );
    fake.push_pull(PULL, "parser.txt", "new").await;
    assert!(ask(&["3.x"]).await.unwrap_err().contains("not merged"));
    fake.merge_pull(PULL, Merge::Commit, &[]).await;
    assert!(ask(&[]).await.unwrap_err().contains("at least one branch"));
    assert!(ask(&["main"]).await.unwrap_err().contains("itself"));
    for missing in ["4.x", "", "../../secrets"] {
        let error = ask(&["3.x", missing]).await.unwrap_err();
        assert!(error.contains("no branch"), "{missing}: {error}");
    }
    assert_eq!(fake.svc.store.recent(9).unwrap().len(), 0);
    assert_eq!(ask(&["3.x", " 3.x"]).await, Ok(1), "each branch once");
    let claims = backport(&fake.svc, "me/app#300", &["3.x".into()]).await;
    assert!(matches!(claims.unwrap()[0], Claimed::Exists(_)));
}

/// A branch that took `main` in on the way: its merge commits cannot be picked,
/// and hold what the pull request did not change.
#[tokio::test]
async fn a_pull_request_with_merges_in_it_goes_as_one_commit() {
    let fake = maintained().await;
    fake.push_pull(PULL, "parser.txt", "first").await;
    fake.upstream_commit("meanwhile.txt", "x").await;
    let branch = format!("theirs-{PULL}");
    let work = fake.dir.path().join("push-work");
    let fetch = ["fetch", "-q", "origin"];
    let id = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let merge = [&id[..], &["merge", "-q", "--no-edit", "origin/main"]].concat();
    for args in [&fetch[..], &merge, &["push", "-q", "origin", &branch]] {
        let limit = std::time::Duration::from_secs(60);
        crate::process::capture("git", args, &work, limit)
            .await
            .unwrap();
    }
    fake.push_pull(PULL, "parser.txt", "second").await;
    fake.merge_pull(PULL, Merge::Commit, &[]).await;
    let ticket = fake.drive(claim(&fake, "3.x").await).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{ticket:?}");
    assert_eq!(changed(&ticket).await, "parser.txt");
    let count = ["rev-list", "--count", "upstream/3.x..HEAD"];
    assert_eq!(on_branch(&ticket, &count).await.trim(), "1");
}

/// A run that starts over, after a restart or a retry, picks nothing twice.
#[tokio::test]
async fn picking_again_adds_nothing() {
    let fake = maintained().await;
    merged(&fake, Merge::Rebase).await;
    let ticket = fake.drive(claim(&fake, "3.x").await).await;
    let head = on_branch(&ticket, &["rev-parse", "HEAD"]).await;
    let mut job = crate::lifecycle::Job::new(&fake.svc, ticket.clone(), None).unwrap();
    let again = job.cherry_pick().await.unwrap();
    assert!(matches!(again, super::Backported::Clean), "{again:?}");
    assert_eq!(on_branch(&ticket, &["rev-parse", "HEAD"]).await, head);
}
