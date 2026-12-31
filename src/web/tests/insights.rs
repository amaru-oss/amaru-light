use super::*;
use crate::db::RecordCost;
use crate::testing::Fake;
use crate::ticket::State;

const YEAR: &str = "from=2026-01-01T00:00:00Z&to=2026-12-31T00:00:00Z";

/// This hour and the ones around it, as a query.
fn now() -> String {
    let at = |hours| (chrono::Utc::now() + chrono::Duration::hours(hours)).format("%FT%TZ");
    format!("from={}&to={}", at(-1), at(1))
}

/// A ticket of me/app that went through `states`, and one session of `usd`.
async fn ticket(fake: &Fake, number: u64, states: &[State], usd: Option<f64>) -> i64 {
    let store = &fake.svc.store;
    let mut ticket = fake.claim(number).await;
    for &to in states {
        let from = std::mem::replace(&mut ticket.state, to);
        let mut payload = json!({ "from": from, "to": to, "reason": "it asks" });
        if to == State::Done {
            // As `lifecycle::finish` writes a merge.
            payload = json!({ "to": to });
        }
        store
            .save_with_event(&mut ticket, None, "STATE", &payload)
            .unwrap();
    }
    let cost = RecordCost {
        ticket_id: Some(ticket.id),
        repo: "me/app".into(),
        runtime: "claude".into(),
        cost_usd: usd,
        ..RecordCost::default()
    };
    store.record_cost(&cost).unwrap();
    ticket.id
}

#[tokio::test]
async fn tells_what_was_finished_and_what_it_cost() {
    let fake = Fake::new("").await;
    ticket(
        &fake,
        1,
        &[State::Checking, State::AwaitingReview, State::Done],
        Some(2.0),
    )
    .await;
    let cancelled = ticket(&fake, 2, &[State::Blocked, State::Cancelled], Some(3.0)).await;
    ticket(&fake, 3, &[State::Implementing], None).await;
    let app = router(Arc::clone(&fake.svc), None);
    let (status, body) = call(&app, get(&format!("/api/insights?{}", now()))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["merged"], 1);
    assert_eq!(body["unattended"], 1);
    assert_eq!(body["cancelled"], json!([cancelled]));
    assert_eq!(body["blocks"], json!([{ "reason": "it asks", "count": 1 }]));
    let cost = json!({ "usd": 5.0, "sessions": 3, "unpriced": 1, "cancelled_usd": 3.0 });
    assert_eq!(body["cost"], cost);
    assert_eq!(body["agents"][0]["runtime"], "claude");
    assert_eq!(body["costly"].as_array().unwrap().len(), 2);
    assert_eq!(body["costly"][0]["reference"], "me/app#2");
    let url = body["costly"][0]["url"].as_str().unwrap();
    assert!(url.ends_with("/me/app/issues/2"), "{url}");
}

/// The actions of a person, with the events that they really write.
#[tokio::test]
async fn counts_what_a_person_cancels_and_publishes() {
    let fake = Fake::new("").await;
    let store = &fake.svc.store;
    let given_up = ticket(&fake, 1, &[State::Blocked], Some(3.0)).await;
    crate::actions::cancel(&fake.svc, given_up).await.unwrap();
    let id = ticket(&fake, 2, &[State::Implementing, State::Blocked], None).await;
    let mut published = store.get(id).unwrap().unwrap();
    published.blocked_from = Some(State::Implementing);
    crate::actions::save_published(&fake.svc, &mut published, None, "web").unwrap();
    let app = router(Arc::clone(&fake.svc), None);
    let (_, body) = call(&app, get(&format!("/api/insights?{}", now()))).await;
    assert_eq!(body["cancelled"], json!([given_up]));
    assert_eq!(body["cost"]["cancelled_usd"], 3.0);
    assert_eq!(body["blocked"], 2);
    assert_eq!(body["answers_secs"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn keeps_to_the_project_and_the_period() {
    let fake = Fake::new("").await;
    ticket(&fake, 1, &[State::Done], Some(2.0)).await;
    let app = router(Arc::clone(&fake.svc), None);
    let past = "from=2020-01-06T00:00:00Z&to=2020-01-13T00:00:00Z";
    for query in [past.to_owned(), format!("{}&project=me/other", now())] {
        let (status, body) = call(&app, get(&format!("/api/insights?{query}"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["merged"], 0, "{query}");
        assert_eq!(body["cost"]["sessions"], 0, "{query}");
    }
    let (_, body) = call(
        &app,
        get(&format!("/api/insights?{}&project=ME/App", now())),
    )
    .await;
    assert_eq!(body["merged"], 1);
}

#[tokio::test]
async fn refuses_a_bad_period_or_project() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), None);
    for query in [
        "from=monday&to=2026-12-28T00:00:00Z".to_owned(),
        "from=2026-12-28T00:00:00Z&to=2026-12-21T00:00:00Z".to_owned(),
        "from=2020-01-01T00:00:00Z&to=2026-12-21T00:00:00Z".to_owned(),
        format!("{YEAR}&project=nope"),
    ] {
        let (status, body) = call(&app, get(&format!("/api/insights?{query}"))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
        assert!(body["error"].as_str().is_some());
    }
}

#[tokio::test]
async fn needs_a_token_like_the_other_reads() {
    let fake = Fake::new("").await;
    let app = router(Arc::clone(&fake.svc), Some("secret".into()));
    let (status, _) = call(&app, get(&format!("/api/insights?{YEAR}"))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
