//! What reviewers say about single lines of the change.

use super::*;

const ON_LINES: &str = r#"{"contract":2,"outcome":"completed","summary":"It breaks","outputs":{"verdict":"request_changes","comments":[
    {"path":"parser.txt","line":1,"body":"This never ends"},
    {"path":"parser.txt","line":40,"body":"Far away"},
    {"path":"README.md","line":1,"body":"Not changed"}]}}"#;

/// What a reviewer says about a line goes next to it, or into the review when
/// the diff does not show that line.
#[tokio::test]
async fn findings_go_next_to_their_lines() {
    let (fake, scheduler) = reviewing(", agents: [claude, other], verdict: true").await;
    fake.verdicts(&[ON_LINES, APPROVE]);
    fake.push_pull(300, "parser.txt", "new").await;
    settle(&scheduler).await;
    let posted = reviews(&fake);
    assert_eq!(posted.len(), 1);
    let review = &posted[0];
    assert_eq!(review.comments.len(), 1, "{review:#?}");
    let comment = &review.comments[0];
    assert_eq!((comment.path.as_str(), comment.line), ("parser.txt", 1));
    assert_eq!(comment.body, "**claude**\n\nThis never ends");
    let body = &review.body;
    assert!(!body.contains("This never ends"), "{body}");
    assert!(body.contains("### `parser.txt:40`\n\nFar away"), "{body}");
    assert!(body.contains("### `README.md:1`\n\nNot changed"), "{body}");
}

/// GitHub can refuse a line that looked right. The review goes out all the
/// same, with its verdict when only the line was refused.
#[tokio::test]
async fn comments_github_refuses_go_into_the_review() {
    for (verdict_error, verdict) in [
        (None, Verdict::RequestChanges),
        (Some("Can not request changes".to_owned()), Verdict::Comment),
    ] {
        let (fake, scheduler) = reviewing(", verdict: true").await;
        fake.verdicts(&[ON_LINES]);
        fake.forge.state().line_error = Some("Line could not be resolved".into());
        fake.forge.state().verdict_error = verdict_error;
        fake.push_pull(300, "parser.txt", "new").await;
        settle(&scheduler).await;
        let posted = reviews(&fake);
        assert_eq!(posted.len(), 1);
        assert_eq!(
            (posted[0].verdict, &posted[0].comments[..]),
            (verdict, &[][..])
        );
        let body = &posted[0].body;
        assert!(
            body.contains("### `parser.txt:1`\n\nThis never ends"),
            "{body}"
        );
        assert_eq!(latest(&fake).state, State::Done);
    }
}

/// A refused verdict does not cost the comments their place.
#[tokio::test]
async fn a_refused_verdict_keeps_the_comments_on_their_lines() {
    let (fake, scheduler) = reviewing(", verdict: true").await;
    fake.verdicts(&[ON_LINES]);
    fake.forge.state().verdict_error = Some("Can not request changes".into());
    fake.push_pull(300, "parser.txt", "new").await;
    settle(&scheduler).await;
    let posted = reviews(&fake);
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].verdict, Verdict::Comment);
    assert_eq!(posted[0].comments.len(), 1);
}

/// A secret in a comment holds the review back like one in its text.
#[tokio::test]
async fn a_comment_with_a_secret_is_not_posted() {
    let (fake, scheduler) = reviewing("").await;
    let secret = "made-up-secret-value";
    fake.svc.store.set_secret("JIRA_TOKEN", secret).unwrap();
    fake.verdicts(&[&ON_LINES.replace("This never ends", secret)]);
    fake.push_pull(300, "parser.txt", "new").await;
    settle(&scheduler).await;
    assert_eq!(reviews(&fake), []);
    assert_eq!(latest(&fake).state, State::Blocked);
}
