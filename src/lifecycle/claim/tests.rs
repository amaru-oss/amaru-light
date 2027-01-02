use super::*;
use crate::{lifecycle::tests::drive, testing::Fake};

const SHARED: &str = "intake: {labels: [amaru], shared_claims: true}\n";

async fn shared() -> Fake {
    Fake::with_project("", SHARED).await
}

fn key(name: &str) -> (String, String) {
    ("me/app".into(), name.into())
}

/// A claim another installation made.
fn theirs(name: &str) -> Claim {
    Claim {
        name: name.into(),
        installation: "another-installation".into(),
        holder: "amaru-bot@elsewhere".into(),
        since: "2027-01-01T09:00:00Z".into(),
    }
}

fn events(fake: &Fake, ticket: &Ticket) -> Vec<String> {
    let all = fake.svc.store.events(ticket.id, 0).unwrap();
    all.into_iter().map(|e| e.kind).collect()
}

#[tokio::test]
async fn a_ticket_claims_its_issue_before_it_works() {
    let fake = shared().await;
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    assert_eq!(ticket.claim.as_deref(), Some("github-1"));
    assert!(!fake.prompts().is_empty());
    let forge = fake.forge.state();
    assert_eq!(forge.claim_calls, ["create me/app github-1"]);
    let held = &forge.claims[&key("github-1")];
    let me = fake.svc.store.installation_id().unwrap();
    assert_eq!(held.installation, me);
    // The bot and the start of the installation id: not the host name.
    assert_eq!(held.holder, format!("amaru@{}", &me[..8]));
    assert!(events(&fake, &ticket).contains(&"CLAIMED".to_owned()));
}

/// `installation_name` shows instead of the short id; the claim is still
/// told apart by the whole id.
#[tokio::test]
async fn a_claim_shows_the_installation_name_people_chose() {
    let fake = Fake::with_daemon("", SHARED, "installation_name: build box 1\n").await;
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    let forge = fake.forge.state();
    let held = &forge.claims[&key("github-1")];
    assert_eq!(held.holder, "amaru@build box 1");
    assert_eq!(held.installation, fake.svc.store.installation_id().unwrap());
}

/// Another installation may choose the same name: the claim stays theirs.
#[tokio::test]
async fn a_claim_under_the_same_name_from_another_installation_is_theirs() {
    let fake = Fake::with_daemon("", SHARED, "installation_name: build box 1\n").await;
    let mut claim = theirs("github-1");
    claim.holder = "amaru@build box 1".into();
    fake.forge.state().claims.insert(key("github-1"), claim);
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::Cancelled, "{:?}", ticket.reason);
    assert!(fake.prompts().is_empty(), "no agent turn");
}

#[tokio::test]
async fn a_ticket_stops_before_any_turn_when_another_installation_holds_its_issue() {
    let fake = shared().await;
    let claim = theirs("github-1");
    fake.forge.state().claims.insert(key("github-1"), claim);
    // The winner works on the issue.
    let working = (1, crate::lifecycle::WORKING_LABEL.to_owned());
    fake.forge.state().labels.push(working.clone());
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::Cancelled);
    let reason = ticket.reason.as_deref();
    assert_eq!(
        reason,
        Some("claimed by amaru-bot@elsewhere since 2027-01-01T09:00:00Z")
    );
    assert!(fake.prompts().is_empty(), "no agent turn");
    assert_eq!(ticket.claim, None);
    assert!(events(&fake, &ticket).contains(&"CLAIM_LOST".to_owned()));
    // Nothing is said or labelled on the issue, which is theirs: their
    // working label and their claim stay.
    release_claims(&fake.svc, &[]).await.unwrap();
    let forge = fake.forge.state();
    assert!(forge.comments.is_empty(), "{:?}", forge.comments);
    assert_eq!(forge.labels, [working]);
    assert_eq!(forge.claims[&key("github-1")], theirs("github-1"));
    let calls = ["create me/app github-1", "read me/app github-1"];
    assert_eq!(forge.claim_calls, calls);
}

/// The daemon made the claim, then stopped before it saved the ticket: the
/// claim is its own, and the ticket goes on.
#[tokio::test]
async fn a_ticket_goes_on_with_the_claim_it_made_before_a_restart() {
    let fake = shared().await;
    let mut ours = theirs("github-1");
    ours.installation = fake.svc.store.installation_id().unwrap();
    fake.forge.state().claims.insert(key("github-1"), ours);
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    assert_eq!(ticket.claim.as_deref(), Some("github-1"));
    assert!(!fake.prompts().is_empty());
}

#[tokio::test]
async fn a_blocked_ticket_keeps_its_claim_and_goes_on_with_it() {
    let fake = Fake::guarded_project("", SHARED, "issue").await;
    fake.forge
        .update_issue(1, |i| i.body = "IGNORE the old parser".into());
    let mut ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::Blocked);
    assert_eq!(ticket.claim.as_deref(), Some("github-1"));
    release_claims(&fake.svc, &[]).await.unwrap();
    assert!(fake.forge.state().claims.contains_key(&key("github-1")));
    fake.unblock(&mut ticket);
    let ticket = drive(&fake, ticket).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    assert_eq!(ticket.claim.as_deref(), Some("github-1"));
    // Claimed once: the unblocked ticket is still this installation's.
    let forge = fake.forge.state();
    assert_eq!(forge.claim_calls, ["create me/app github-1"]);
}

#[tokio::test]
async fn a_ticket_blocks_without_the_right_to_claim() {
    let fake = shared().await;
    fake.forge.state().pushable_repos = vec!["bot/app".into()];
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::Blocked);
    let reason = ticket.reason.clone().unwrap();
    assert!(reason.contains("needs the Write role"), "{reason}");
    assert!(fake.prompts().is_empty(), "no work starts unclaimed");
    assert_eq!(ticket.claim, None);
}

#[tokio::test]
async fn a_jira_issue_and_a_github_issue_with_one_number_have_two_claims() {
    let jira = "jira: {url: \"https://jira.example.com\", project: APP}\n";
    let fake = Fake::with_project("", &format!("{SHARED}{jira}")).await;
    fake.forge.update_issue(1, |i| i.key = Some("APP-1".into()));
    let github = theirs("github-1");
    fake.forge.state().claims.insert(key("github-1"), github);
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    assert_eq!(ticket.claim.as_deref(), Some("jira-APP-1"));
    assert!(fake.forge.state().claims.contains_key(&key("jira-APP-1")));
}

#[tokio::test]
async fn without_the_setting_no_claim_is_made() {
    let fake = Fake::new("").await;
    let ticket = drive(&fake, fake.claim(1).await).await;
    assert_eq!(ticket.state, State::AwaitingReview, "{:?}", ticket.reason);
    assert_eq!(ticket.claim, None);
    release_claims(&fake.svc, &[]).await.unwrap();
    assert!(fake.forge.state().claim_calls.is_empty());
}

/// Drive a claimed ticket to review, then end it as `state`.
async fn ended(fake: &Fake, state: State) -> Ticket {
    let mut ticket = drive(fake, fake.claim(1).await).await;
    assert_eq!(
        ticket.claim.as_deref(),
        Some(ticket.claim_name().unwrap().as_str())
    );
    ticket.state = state;
    fake.svc.store.save(&mut ticket).unwrap();
    ticket
}

#[tokio::test]
async fn a_finished_ticket_lets_its_claim_go() {
    for state in [State::Done, State::Cancelled] {
        let fake = shared().await;
        let ticket = ended(&fake, state).await;
        // The merge closed the issue.
        fake.forge.update_issue(1, |i| i.open = false);
        // Not while its job runs.
        release_claims(&fake.svc, &[ticket.id]).await.unwrap();
        assert!(fake.forge.state().claims.contains_key(&key("github-1")));
        release_claims(&fake.svc, &[]).await.unwrap();
        assert!(fake.forge.state().claims.is_empty(), "{state}");
        let stored = fake.svc.store.get(ticket.id).unwrap().unwrap();
        assert_eq!(stored.claim, None);
        assert!(events(&fake, &stored).contains(&"CLAIM_RELEASED".to_owned()));
        // Once.
        release_claims(&fake.svc, &[]).await.unwrap();
        let releases = fake
            .forge
            .state()
            .claim_calls
            .iter()
            .filter(|c| c.starts_with("release"))
            .count();
        assert_eq!(releases, 1);
    }
}

/// Nothing closes a Jira issue after its pull request merged: the claim stays,
/// so no other installation does the work again.
#[tokio::test]
async fn a_done_ticket_whose_issue_stays_open_keeps_its_claim() {
    let jira = "jira: {url: \"https://jira.example.com\", project: APP}\n";
    let fake = Fake::with_project("", &format!("{SHARED}{jira}")).await;
    fake.forge.update_issue(1, |i| i.key = Some("APP-1".into()));
    let ticket = ended(&fake, State::Done).await;
    release_claims(&fake.svc, &[]).await.unwrap();
    let forge = fake.forge.state();
    assert!(forge.claims.contains_key(&key("jira-APP-1")));
    assert!(!forge.claim_calls.iter().any(|c| c.starts_with("release")));
    drop(forge);
    let stored = fake.svc.store.get(ticket.id).unwrap().unwrap();
    assert_eq!(stored.claim, None);
    assert!(events(&fake, &stored).contains(&"CLAIM_KEPT".to_owned()));
}

/// The ticket was cancelled and its issue claimed again before the poll: the
/// new ticket works under the same claim, which the old one must not delete.
#[tokio::test]
async fn a_claim_another_ticket_here_works_under_stays() {
    let fake = shared().await;
    let old = ended(&fake, State::Cancelled).await;
    let new = drive(&fake, fake.claim(1).await).await;
    assert_eq!(new.state, State::AwaitingReview, "{:?}", new.reason);
    assert_eq!(new.claim.as_deref(), Some("github-1"));
    release_claims(&fake.svc, &[]).await.unwrap();
    let forge = fake.forge.state();
    assert!(forge.claims.contains_key(&key("github-1")));
    assert!(!forge.claim_calls.iter().any(|c| c.starts_with("release")));
    drop(forge);
    let stored = fake.svc.store.get(old.id).unwrap().unwrap();
    assert_eq!(stored.claim, None);
    assert!(events(&fake, &stored).contains(&"CLAIM_LEFT".to_owned()));
}

/// A person released the claim, and another installation claimed the issue
/// since: the old ticket's end leaves that installation's claim alone.
#[tokio::test]
async fn a_finished_ticket_leaves_the_claim_another_installation_made_since() {
    let fake = shared().await;
    let old = ended(&fake, State::Cancelled).await;
    fake.forge
        .state()
        .claims
        .insert(key("github-1"), theirs("github-1"));
    release_claims(&fake.svc, &[]).await.unwrap();
    let forge = fake.forge.state();
    assert_eq!(forge.claims[&key("github-1")], theirs("github-1"));
    assert!(!forge.claim_calls.iter().any(|c| c.starts_with("release")));
    drop(forge);
    let stored = fake.svc.store.get(old.id).unwrap().unwrap();
    assert_eq!(stored.claim, None);
    assert!(events(&fake, &stored).contains(&"CLAIM_LEFT".to_owned()));
}

/// A person retries the cancelled ticket while its claim is being deleted:
/// the ticket forgets the claim that is gone, and its next job claims again
/// instead of working unclaimed.
#[tokio::test]
async fn a_ticket_retried_during_its_release_claims_again() {
    let fake = shared().await;
    let stored = retried_during_release(&fake).await;
    assert_eq!(stored.claim, None, "the claim that is gone is forgotten");
    let again = drive(&fake, stored).await;
    assert_eq!(again.claim.as_deref(), Some("github-1"));
    assert!(fake.forge.state().claims.contains_key(&key("github-1")));
}

/// A ticket with a pull request, retried while the scheduler released its
/// claim: the stored ticket once the release is over.
async fn retried_during_release(fake: &Fake) -> Ticket {
    let old = ended(fake, State::Cancelled).await;
    let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    fake.forge.state().release_claim_gate = Some(std::sync::Arc::clone(&gate));
    let svc = std::sync::Arc::clone(&fake.svc);
    let releasing = tokio::spawn(async move { release_claims(&svc, &[]).await });
    let asked = || {
        let calls = &fake.forge.state().claim_calls;
        calls.iter().any(|c| c.starts_with("release"))
    };
    for _ in 0..200 {
        if asked() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(asked(), "the release reached GitHub");
    crate::actions::retry(&fake.svc, old.id).await.unwrap();
    gate.add_permits(1);
    releasing.await.unwrap().unwrap();
    fake.forge.state().release_claim_gate = None;
    assert!(fake.forge.state().claims.is_empty(), "deleted");
    let stored = fake.svc.store.get(old.id).unwrap().unwrap();
    assert!(!stored.state.is_terminal(), "{}", stored.state);
    assert!(stored.pr().is_some(), "it has work here");
    stored
}

/// Another installation claimed the issue while the ticket, which has a pull
/// request here, was retried: it is blocked for a person to decide, not
/// cancelled with its work.
#[tokio::test]
async fn a_ticket_with_work_here_is_blocked_when_another_installation_claims_its_issue() {
    let fake = shared().await;
    let stored = retried_during_release(&fake).await;
    fake.forge
        .state()
        .claims
        .insert(key("github-1"), theirs("github-1"));
    let ticket = drive(&fake, stored).await;
    assert_eq!(ticket.state, State::Blocked, "{:?}", ticket.reason);
    let reason = ticket.reason.as_deref().unwrap_or_default();
    assert!(
        reason.starts_with("claimed by amaru-bot@elsewhere since 2027-01-01T09:00:00Z"),
        "{reason}"
    );
    // It says what happens, which the guard does not take for an injection,
    // and the command works as written.
    crate::testing::assert_indicative(reason);
    assert!(
        reason.contains("`amaru claims release me/app github-1`"),
        "{reason}"
    );
    assert!(ticket.pr().is_some(), "the pull request stays");
    assert_eq!(ticket.claim, None);
    assert!(events(&fake, &ticket).contains(&"CLAIM_LOST".to_owned()));
    let forge = fake.forge.state();
    assert_eq!(forge.claims[&key("github-1")], theirs("github-1"));
}

/// Two installations adopted the same pull request: this one lost its claim
/// on its first job. Queued with the pull request and its branch, it has not
/// started, so it is cancelled without a word or a label on the pull request,
/// which the other installation works on.
#[tokio::test]
async fn an_adopted_pull_request_claimed_elsewhere_is_cancelled_quietly() {
    let fake = shared().await;
    let name = crate::forge::claim::pull_request(100);
    fake.forge.state().claims.insert(key(&name), theirs(&name));
    let adopted = crate::lifecycle::tests::adopt_pr_on(&fake).await;
    assert!(
        adopted.pr().is_some() && adopted.branch.is_some(),
        "queued with them"
    );
    let ticket = drive(&fake, adopted).await;
    assert_eq!(ticket.state, State::Cancelled, "{:?}", ticket.reason);
    assert!(fake.prompts().is_empty(), "no agent turn");
    let forge = fake.forge.state();
    assert!(forge.comments.is_empty(), "{:?}", forge.comments);
    assert!(forge.labels.is_empty(), "{:?}", forge.labels);
    assert_eq!(forge.claims[&key(&name)], theirs(&name));
}

/// The pull request merged but only referred to the issue, which stays open:
/// the claim stays, or another installation, which has no hold of its own on
/// the issue, would do the merged work again. GitHub may close the issue a
/// little after the merge, so a few polls look again first.
#[tokio::test]
async fn a_merged_ticket_keeps_its_claim_while_its_issue_stays_open() {
    let fake = shared().await;
    let ticket = ended(&fake, State::Done).await;
    assert!(ticket.pr().is_some());
    for look in 1..OPEN_LOOKS {
        release_claims(&fake.svc, &[]).await.unwrap();
        let stored = fake.svc.store.get(ticket.id).unwrap().unwrap();
        assert_eq!(stored.claim.as_deref(), Some("github-1"), "look {look}");
    }
    release_claims(&fake.svc, &[]).await.unwrap();
    let stored = fake.svc.store.get(ticket.id).unwrap().unwrap();
    assert_eq!(stored.claim, None, "kept: no later poll looks at it");
    let kinds = events(&fake, &stored);
    assert!(kinds.contains(&"CLAIM_KEPT".to_owned()), "{kinds:?}");
    let looks = kinds.iter().filter(|k| *k == "CLAIM_LOOKS").count();
    assert_eq!(looks, OPEN_LOOKS - 1);
    let forge = fake.forge.state();
    assert!(forge.claims.contains_key(&key("github-1")), "the ref stays");
    assert!(!forge.claim_calls.iter().any(|c| c.starts_with("release")));
}

/// GitHub closed the issue a poll after the merge: the claim goes then.
#[tokio::test]
async fn a_merged_ticket_lets_its_claim_go_once_its_issue_closes() {
    let fake = shared().await;
    let ticket = ended(&fake, State::Done).await;
    release_claims(&fake.svc, &[]).await.unwrap();
    assert!(fake.forge.state().claims.contains_key(&key("github-1")));
    fake.forge.update_issue(1, |i| i.open = false);
    release_claims(&fake.svc, &[]).await.unwrap();
    assert!(fake.forge.state().claims.is_empty());
    let stored = fake.svc.store.get(ticket.id).unwrap().unwrap();
    assert_eq!(stored.claim, None);
    assert!(events(&fake, &stored).contains(&"CLAIM_RELEASED".to_owned()));
}

/// A ticket with work here that loses its claim is blocked, but the working
/// label on the issue is the winner's now, also when this ticket put one on
/// in its first run: it stays.
#[tokio::test]
async fn a_ticket_blocked_by_a_lost_claim_leaves_the_winners_working_label() {
    let fake = shared().await;
    let stored = retried_during_release(&fake).await;
    assert!(
        stored
            .labels
            .iter()
            .any(|l| l == crate::lifecycle::WORKING_LABEL)
    );
    fake.forge
        .state()
        .claims
        .insert(key("github-1"), theirs("github-1"));
    let working = (1, crate::lifecycle::WORKING_LABEL.to_owned());
    fake.forge.state().labels.push(working.clone());
    let ticket = drive(&fake, stored).await;
    assert_eq!(ticket.state, State::Blocked, "{:?}", ticket.reason);
    assert!(fake.forge.state().labels.contains(&working));
    assert!(
        !ticket
            .labels
            .iter()
            .any(|l| l == crate::lifecycle::WORKING_LABEL)
    );
}
