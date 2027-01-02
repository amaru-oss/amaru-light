use super::super::tests::scheduler;
use super::*;
use crate::{
    db::dispatch::RuleAction,
    testing::Fake,
    ticket::{AdoptMode, Origin, Ticket},
};
use std::sync::Arc;

/// No pull request adopted.
const NONE: [u64; 0] = [];

/// The rule that decides `change` of `pull` when it is the only change.
fn rule_for(rules: &[DispatchRule], pull: &Pull, change: &Change) -> Option<DispatchRule> {
    let found = candidates(rules, pull, std::slice::from_ref(change));
    found.into_iter().next().map(|(rule, _)| rule)
}

fn pull(number: u64) -> Pull {
    Pull {
        number,
        open: true,
        author: "alice".into(),
        labels: vec!["deps".into()],
        base_ref: "main".into(),
        head_ref: "feature".into(),
        head_sha: "a1".into(),
        ..Pull::default()
    }
}

fn rule(event: PullEvent, action: RuleAction) -> DispatchRule {
    DispatchRule {
        id: None,
        event,
        label: None,
        authors: Vec::new(),
        include_drafts: false,
        base: None,
        action,
        enabled: true,
    }
}

fn labeled(label: &str) -> Change {
    Change {
        event: PullEvent::Labeled,
        label: Some(label.into()),
    }
}

fn events(changes: &[Change]) -> Vec<(PullEvent, Option<&str>)> {
    changes
        .iter()
        .map(|c| (c.event, c.label.as_deref()))
        .collect()
}

#[test]
fn tells_each_event_of_a_pull_request() {
    let was = pull(1);
    let seen = Seen::of(&was);
    assert_eq!(changes(Some(&seen), &was), [], "nothing changed");

    let opened = changes(None, &was);
    let expected = [
        (PullEvent::Opened, None),
        (PullEvent::Labeled, Some("deps")),
    ];
    assert_eq!(events(&opened), expected, "opened with its label");
}

#[test]
fn tells_a_push_a_new_label_and_the_end_of_a_draft() {
    let was = pull(1);
    let seen = Seen::of(&was);
    let pushed = Pull {
        head_sha: "b2".into(),
        ..was.clone()
    };
    assert_eq!(
        events(&changes(Some(&seen), &pushed)),
        [(PullEvent::Pushed, None)]
    );

    let more = Pull {
        labels: vec!["DEPS".into(), "amaru-adopt".into()],
        ..was.clone()
    };
    let expected = [(PullEvent::Labeled, Some("amaru-adopt"))];
    assert_eq!(
        events(&changes(Some(&seen), &more)),
        expected,
        "a new label only"
    );

    let draft = Seen {
        draft: true,
        ..seen.clone()
    };
    let ready = changes(Some(&draft), &was);
    assert_eq!(events(&ready), [(PullEvent::ReadyForReview, None)]);
    let back = Pull { draft: true, ..was };
    assert_eq!(changes(Some(&seen), &back), [], "a draft again is no event");
}

#[test]
fn the_first_rule_that_matches_decides() {
    let opened = Change::of(PullEvent::Opened);
    let ignore = DispatchRule {
        authors: vec!["ALICE".into()],
        ..rule(PullEvent::Opened, RuleAction::Ignore)
    };
    let babysit = rule(PullEvent::Opened, RuleAction::Babysit);
    let takeover = rule(PullEvent::Opened, RuleAction::Takeover);
    let rules = [ignore.clone(), babysit.clone(), takeover.clone()];
    let found = rule_for(&rules, &pull(1), &opened).unwrap();
    assert_eq!(found.action, RuleAction::Ignore, "ignore stops the others");
    let bob = Pull {
        author: "bob".into(),
        ..pull(1)
    };
    let found = rule_for(&rules, &bob, &opened).unwrap();
    assert_eq!(found.action, RuleAction::Babysit, "the first that matches");
    let off = DispatchRule {
        enabled: false,
        ..babysit
    };
    let later = [off, takeover];
    let found = rule_for(&later, &bob, &opened).unwrap();
    assert_eq!(
        found.action,
        RuleAction::Takeover,
        "a disabled rule is skipped"
    );
    assert!(rule_for(&rules, &bob, &Change::of(PullEvent::Pushed)).is_none());
}

#[test]
fn rule_order_decides_whatever_order_the_changes_came_in() {
    let ignore = labeled_rule("do-not-touch", RuleAction::Ignore);
    let rules = [ignore, rule(PullEvent::Opened, RuleAction::Takeover)];
    let opened = pull(1);
    let found = candidates(&rules, &opened, &changes(None, &opened));
    let found: Vec<_> = found.iter().map(|(r, c)| (r.action, c.event)).collect();
    assert_eq!(found, [(RuleAction::Takeover, PullEvent::Opened)]);
    let marked = Pull {
        labels: vec!["do-not-touch".into()],
        ..pull(1)
    };
    let found = candidates(&rules, &marked, &changes(None, &marked));
    let found: Vec<_> = found.iter().map(|(r, c)| (r.action, c.event)).collect();
    assert_eq!(
        found,
        [
            (RuleAction::Ignore, PullEvent::Labeled),
            (RuleAction::Takeover, PullEvent::Opened)
        ],
        "the rules in their order, though opened comes first"
    );
}

#[test]
fn a_labeled_rule_takes_only_its_label() {
    let opened = Change::of(PullEvent::Opened);
    let takes = |r: DispatchRule, p: &Pull, c: &Change| rule_for(&[r], p, c).is_some();
    let adopt = DispatchRule {
        label: Some("Amaru-Adopt".into()),
        ..rule(PullEvent::Labeled, RuleAction::Takeover)
    };
    assert!(
        takes(adopt.clone(), &pull(1), &labeled("amaru-adopt")),
        "any case"
    );
    assert!(
        !takes(adopt.clone(), &pull(1), &labeled("deps")),
        "another label"
    );
    assert!(!takes(adopt, &pull(1), &opened), "another event");
}

fn takes(rule: DispatchRule, pull: &Pull) -> bool {
    rule_for(&[rule], pull, &Change::of(PullEvent::Opened)).is_some()
}

#[test]
fn a_rule_takes_only_the_labels_and_authors_it_names() {
    let has_label = |label: &str| DispatchRule {
        label: Some(label.into()),
        ..rule(PullEvent::Opened, RuleAction::Babysit)
    };
    assert!(takes(has_label("DEPS"), &pull(1)));
    assert!(!takes(has_label("wip"), &pull(1)));

    let by = DispatchRule {
        authors: vec!["renovate-bot".into(), "Alice".into()],
        ..rule(PullEvent::Opened, RuleAction::Babysit)
    };
    assert!(takes(by.clone(), &pull(1)));
    let bob = Pull {
        author: "bob".into(),
        ..pull(1)
    };
    assert!(!takes(by, &bob));
}

#[test]
fn a_rule_takes_drafts_and_other_bases_only_when_it_says_so() {
    let draft = Pull {
        draft: true,
        ..pull(1)
    };
    let any = rule(PullEvent::Opened, RuleAction::Babysit);
    assert!(!takes(any.clone(), &draft), "drafts are left out");
    let drafts = DispatchRule {
        include_drafts: true,
        ..any
    };
    assert!(takes(drafts, &draft));

    let onto = |base: &str| DispatchRule {
        base: Some(base.into()),
        ..rule(PullEvent::Opened, RuleAction::Babysit)
    };
    assert!(takes(onto("main"), &pull(1)));
    assert!(!takes(onto("3.x"), &pull(1)));
}

/// A project whose rules are `rules`, after the first listing of its open pull
/// requests, `open` of them opened before it by `contributor`.
async fn watching(fake: &Fake, rules: &[DispatchRule], open: &[u64]) -> Arc<Scheduler> {
    for number in open {
        fake.push_pull(*number, "old.txt", "old").await;
    }
    fake.svc.store.set_dispatch_rules("me/app", rules).unwrap();
    let scheduler = scheduler(fake, Intake::Autonomous);
    scheduler.dispatch_pulls().await.unwrap();
    scheduler
}

/// The unfinished tickets, oldest first.
fn tickets(fake: &Fake) -> Vec<Ticket> {
    fake.svc.store.unfinished().unwrap()
}

fn adopted(fake: &Fake) -> Vec<u64> {
    let all = tickets(fake);
    let by_rules = all.iter().filter(|t| t.origin == Origin::Adopted);
    by_rules.map(|t| t.number).collect()
}

fn dispatched(fake: &Fake, ticket: &Ticket) -> Vec<serde_json::Value> {
    let events = fake.svc.store.events(ticket.id, 0).unwrap();
    let why = events.into_iter().filter(|e| e.kind == "DISPATCHED");
    why.map(|e| e.payload).collect()
}

#[tokio::test]
async fn adopts_a_pull_request_opened_after_the_first_listing() {
    let fake = Fake::new("").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Babysit)];
    let scheduler = watching(&fake, &rules, &[300]).await;
    assert_eq!(adopted(&fake), NONE, "what was open at the start is left");
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "nothing happened");

    fake.push_pull(301, "new.txt", "new").await;
    scheduler.dispatch_pulls().await.unwrap();
    let all = tickets(&fake);
    assert_eq!(adopted(&fake), [301]);
    let ticket = &all[0];
    assert_eq!(ticket.kind, Kind::PullRequest);
    assert_eq!(
        ticket.impl_data().and_then(|d| d.adopt_mode),
        Some(AdoptMode::Babysit)
    );
    let id = fake.svc.store.dispatch_rules("me/app").unwrap()[0].id;
    let expected = json!({ "rule_id": id, "event": "opened" });
    assert_eq!(dispatched(&fake, ticket), [expected]);

    // Its next push finds it taken.
    fake.push_pull(301, "new.txt", "newer").await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(tickets(&fake).len(), 1);
}

#[tokio::test]
async fn adopts_on_a_push_a_label_and_the_end_of_a_draft() {
    let fake = Fake::new("").await;
    let adopt = DispatchRule {
        label: Some("amaru-adopt".into()),
        ..rule(PullEvent::Labeled, RuleAction::Takeover)
    };
    let rules = [
        rule(PullEvent::Pushed, RuleAction::Babysit),
        adopt,
        rule(PullEvent::ReadyForReview, RuleAction::Babysit),
    ];
    let scheduler = watching(&fake, &rules, &[300, 301, 302]).await;
    fake.update_pull(302, |p| p.draft = true);
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE);

    fake.push_pull(300, "old.txt", "pushed").await;
    fake.update_pull(301, |p| p.labels.push("amaru-adopt".into()));
    fake.update_pull(302, |p| p.draft = false);
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [300, 301, 302]);
    let all = tickets(&fake);
    let label = &dispatched(&fake, &all[1])[0];
    assert_eq!(
        (&label["event"], &label["label"]),
        (&json!("labeled"), &json!("amaru-adopt"))
    );
    assert_eq!(
        all[1].impl_data().and_then(|d| d.adopt_mode),
        Some(AdoptMode::Takeover)
    );
    assert_eq!(dispatched(&fake, &all[2])[0]["event"], "ready_for_review");
}

/// A listing that fails tells nothing, and the next one tells what happened
/// since the last that worked, once: nothing more when nothing did.
#[tokio::test]
async fn a_failed_listing_keeps_what_was_seen() {
    let fake = Fake::new("").await;
    fake.forge.state().listing_failures = 1;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[300]).await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "the first listing that works sets it");

    fake.forge.state().listing_failures = 1;
    scheduler.dispatch_pulls().await.unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "nothing happened meanwhile");

    fake.forge.state().listing_failures = 1;
    fake.push_pull(301, "new.txt", "new").await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE);
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [301]);
    assert_eq!(fake.forge.state().listings, 6);
}

#[tokio::test]
async fn a_project_without_rules_lists_nothing() {
    let fake = Fake::new("").await;
    let off = DispatchRule {
        enabled: false,
        ..rule(PullEvent::Opened, RuleAction::Babysit)
    };
    let scheduler = watching(&fake, std::slice::from_ref(&off), &[300]).await;
    fake.push_pull(301, "new.txt", "new").await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(fake.forge.state().listings, 0);

    // Turned on, it starts from what is open then.
    let on = DispatchRule {
        enabled: true,
        ..off
    };
    fake.svc.store.set_dispatch_rules("me/app", &[on]).unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE);
    assert_eq!(fake.forge.state().listings, 1);
}

/// Pull requests come from GitHub in a Jira project too, but its tickets cannot
/// adopt one (`actions::claim` refuses): its rules cost no request.
#[tokio::test]
async fn a_project_whose_issues_live_elsewhere_lists_nothing() {
    let fake = Fake::jira().await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "new.txt", "new").await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(fake.forge.state().listings, 0);
    assert_eq!(adopted(&fake), NONE);
}

#[tokio::test]
async fn leaves_the_bots_own_pull_requests() {
    let fake = Fake::with_bot_login("bot").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "a.txt", "a").await;
    fake.update_pull(301, |p| p.author = "Bot".into());
    fake.push_pull(302, "b.txt", "b").await;
    let prefix = fake
        .svc
        .settings
        .project("me/app")
        .unwrap()
        .branch_prefix
        .clone();
    fake.update_pull(302, |p| p.head_ref = format!("{prefix}7-fix"));
    fake.push_pull(303, "c.txt", "c").await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [303]);
}

#[tokio::test]
async fn an_ignore_rule_keeps_a_later_rule_from_adopting() {
    let fake = Fake::new("").await;
    let ignore = DispatchRule {
        label: Some("WIP".into()),
        ..rule(PullEvent::Opened, RuleAction::Ignore)
    };
    let rules = [ignore, rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "a.txt", "a").await;
    fake.update_pull(301, |p| p.labels = vec!["wip".into()]);
    fake.push_pull(302, "b.txt", "b").await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [302]);
}

/// An ignore rule on a label holds a pull request opened with it, though
/// the event of the rule under it, opened, comes first.
#[tokio::test]
async fn an_ignore_rule_on_a_label_holds_a_pull_request_opened_with_it() {
    let fake = Fake::new("").await;
    let ignore = labeled_rule("do-not-touch", RuleAction::Ignore);
    let rules = [ignore, rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "a.txt", "a").await;
    fake.update_pull(301, |p| p.labels = vec!["do-not-touch".into()]);
    scheduler.dispatch_pulls().await.unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE);
}

/// An ignore rule on who opened a pull request holds it, though a label it
/// was opened with matches the rule under it.
#[tokio::test]
async fn an_ignore_rule_on_the_author_holds_the_labels_it_was_opened_with() {
    let fake = Fake::new("").await;
    let ignore = DispatchRule {
        authors: vec!["dependabot[bot]".into()],
        ..rule(PullEvent::Opened, RuleAction::Ignore)
    };
    let takeover = labeled_rule("dependencies", RuleAction::Takeover);
    let scheduler = watching(&fake, &[ignore, takeover], &[]).await;
    fake.push_pull(301, "a.txt", "a").await;
    fake.update_pull(301, |p| {
        p.author = "dependabot[bot]".into();
        p.labels = vec!["dependencies".into()];
    });
    scheduler.dispatch_pulls().await.unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE);
}

#[tokio::test]
async fn leaves_a_pull_request_that_has_a_ticket() {
    let fake = Fake::new("").await;
    let rules = [rule(PullEvent::Pushed, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[300]).await;
    let opts = ClaimOpts {
        adopt_mode: Some(AdoptMode::Babysit),
        ..ClaimOpts::default()
    };
    let claimed = actions::claim(&fake.svc, "https://github.com/me/app/pull/300", opts).await;
    assert!(matches!(claimed.unwrap(), Claimed::Queued(_)));
    fake.push_pull(300, "old.txt", "pushed").await;
    scheduler.dispatch_pulls().await.unwrap();
    let all = tickets(&fake);
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].impl_data().and_then(|d| d.adopt_mode),
        Some(AdoptMode::Babysit),
        "a person's choice"
    );
    assert_eq!(dispatched(&fake, &all[0]), Vec::<serde_json::Value>::new());
}

/// A claim that fails, as when GitHub answers a 502, is tried again at the
/// next poll without anything new happening.
#[tokio::test]
async fn a_failed_claim_is_tried_again_at_the_next_poll() {
    let fake = Fake::new("").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "new.txt", "new").await;
    fake.forge.state().pr_failures = 1;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "GitHub failed");
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [301]);
}

/// A claim that keeps failing is given up after so many polls.
#[tokio::test]
async fn gives_up_a_claim_that_keeps_failing() {
    let fake = Fake::new("").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "new.txt", "new").await;
    let tries = usize::try_from(MAX_TRIES).unwrap();
    fake.forge.state().pr_failures = tries + 1;
    for _ in 0..=tries {
        scheduler.dispatch_pulls().await.unwrap();
    }
    assert_eq!(adopted(&fake), NONE);
    assert_eq!(fake.forge.state().pr_failures, 1, "tried {tries} times");
}

/// A project that pushes from its fork, and cannot push to the branches of
/// `me/app`, where the pull requests people open live here.
async fn without_push_access() -> Fake {
    let fake = Fake::with_project("", "fork: bot/app\n").await;
    fake.forge.state().pushable_repos = vec!["bot/app".into()];
    fake
}

fn labeled_rule(label: &str, action: RuleAction) -> DispatchRule {
    DispatchRule {
        label: Some(label.into()),
        ..rule(PullEvent::Labeled, action)
    }
}

/// A babysit the bot cannot push for is not asked again at the same head, and
/// leaves the pull request to a rule that takes it over.
#[tokio::test]
async fn a_refused_babysit_is_not_asked_again_and_leaves_a_takeover_free() {
    let fake = without_push_access().await;
    let rules = [
        labeled_rule("babysit-me", RuleAction::Babysit),
        labeled_rule("amaru-adopt", RuleAction::Takeover),
    ];
    let scheduler = watching(&fake, &rules, &[300]).await;
    let relabel = |label: &'static str| {
        fake.update_pull(300, |p| p.labels.retain(|l| l != label));
        fake.update_pull(300, |p| p.labels.push(label.into()));
    };
    relabel("babysit-me");
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "the bot cannot push there");

    // A read of the pull request, which a claim starts with, would fail.
    fake.forge.state().pr_failures = 1;
    fake.update_pull(300, |p| p.labels.retain(|l| l != "babysit-me"));
    scheduler.dispatch_pulls().await.unwrap();
    relabel("babysit-me");
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(fake.forge.state().pr_failures, 1, "not asked again");
    fake.forge.state().pr_failures = 0;

    relabel("amaru-adopt");
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [300]);
    let mode = tickets(&fake)[0].impl_data().and_then(|d| d.adopt_mode);
    assert_eq!(mode, Some(AdoptMode::Takeover));
}

/// A pull request that a ticket reviews is adopted once the review ends, not
/// passed over.
#[tokio::test]
async fn adopts_once_the_review_of_the_pull_request_ends() {
    let fake = Fake::new("").await;
    let scheduler = watching(
        &fake,
        &[labeled_rule("amaru-adopt", RuleAction::Takeover)],
        &[300],
    )
    .await;
    let review = ClaimOpts {
        review: true,
        ..ClaimOpts::default()
    };
    let reference = "https://github.com/me/app/pull/300";
    let queued = actions::claim(&fake.svc, reference, review).await.unwrap();
    assert!(matches!(queued, Claimed::Queued(_)));
    let reviewing = fake
        .svc
        .store
        .open_ticket("me/app", &Kind::PullRequest, 300);
    let reviewing = reviewing.unwrap().unwrap();
    fake.update_pull(300, |p| p.labels.push("amaru-adopt".into()));
    scheduler.dispatch_pulls().await.unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "it is being reviewed");
    actions::cancel(&fake.svc, reviewing.id).await.unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [300]);
}

#[tokio::test]
async fn adopts_only_so_many_in_a_poll_and_the_rest_at_the_next() {
    let fake = Fake::new("").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    let opened: Vec<u64> = (301..=307).collect();
    for number in &opened {
        fake.push_pull(*number, &format!("{number}.txt"), "x").await;
    }
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), opened[..MAX_PER_POLL]);
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), opened);
}

/// Two changes of one pull request asking for the same action share the
/// tries: giving up one does not start the count again for the other.
#[tokio::test]
async fn gives_up_once_for_two_changes_that_ask_the_same() {
    let fake = Fake::new("").await;
    let rules = [
        rule(PullEvent::Opened, RuleAction::Takeover),
        labeled_rule("deps", RuleAction::Takeover),
    ];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "new.txt", "new").await;
    fake.update_pull(301, |p| p.labels = vec!["deps".into()]);
    let tries = usize::try_from(MAX_TRIES).unwrap();
    let failures = 4 * tries;
    fake.forge.state().pr_failures = failures;
    for _ in 0..3 * tries {
        scheduler.dispatch_pulls().await.unwrap();
    }
    assert_eq!(adopted(&fake), NONE);
    let left = fake.forge.state().pr_failures;
    assert_eq!(failures - left, tries, "tried {} times", failures - left);
}

/// A skip label, such as `amaru:hold`, keeps the rules off a pull request
/// until it is taken off, as it keeps the intakes off.
#[tokio::test]
async fn a_skip_label_holds_the_adoption_until_it_goes() {
    let fake = Fake::new("").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[]).await;
    fake.push_pull(301, "new.txt", "new").await;
    fake.update_pull(301, |p| p.labels = vec!["AMARU:HOLD".into()]);
    scheduler.dispatch_pulls().await.unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "held");
    fake.update_pull(301, |p| p.labels.clear());
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [301]);
}

/// While the agents cannot work, the first listing still sets what was open,
/// so that what opens meanwhile is adopted once they can, not taken for the
/// baseline.
#[tokio::test]
async fn sets_the_baseline_while_the_agents_cannot_work() {
    let fake = Fake::new("").await;
    fake.push_pull(300, "old.txt", "old").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    fake.svc.store.set_dispatch_rules("me/app", &rules).unwrap();
    let scheduler = scheduler(&fake, Intake::Autonomous);
    let project = fake.svc.settings.project("me/app").unwrap();
    let agents = fake.svc.project_agents(project).unwrap();
    for agent in &agents {
        let detail = "signed out".to_owned();
        fake.svc.sign_ins.reject(agent, "nobody", detail, None);
    }
    assert!(!scheduler.can_work(project));
    scheduler.dispatch_pulls().await.unwrap();
    fake.push_pull(301, "new.txt", "new").await;
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "the agents cannot work");
    assert_eq!(fake.forge.state().listings, 1, "only the baseline");

    fake.svc.sign_ins.signed_in_again("nobody");
    for agent in &agents {
        let ready = crate::login::Readiness {
            ready: true,
            detail: String::new(),
            checked_at: crate::db::now(),
            cloud_fingerprint: None,
        };
        fake.svc.sign_ins.record(agent, "nobody", ready);
    }
    assert!(scheduler.can_work(project));
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [301]);
}

/// A listing of several pages can leave out an open pull request when another
/// closes between two pages: one listing without it does not make it read as
/// opened when it comes back. Two in a row do.
#[tokio::test]
async fn a_pull_request_one_listing_misses_is_not_opened_again() {
    let fake = Fake::new("").await;
    let rules = [rule(PullEvent::Opened, RuleAction::Takeover)];
    let scheduler = watching(&fake, &rules, &[300]).await;
    let listed = |open: bool| fake.update_pull(300, |p| p.open = open);
    listed(false);
    scheduler.dispatch_pulls().await.unwrap();
    listed(true);
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), NONE, "missed once");

    listed(false);
    scheduler.dispatch_pulls().await.unwrap();
    scheduler.dispatch_pulls().await.unwrap();
    listed(true);
    scheduler.dispatch_pulls().await.unwrap();
    assert_eq!(adopted(&fake), [300], "gone for two listings, then opened");
}
