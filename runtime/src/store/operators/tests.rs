use super::*;
use crate::store::database::tests::Place;
use sqlx::AssertSqlSafe;

async fn set(database: &Database, change: &str) {
    let change = AssertSqlSafe(change.to_owned());
    let past = Utc::now() - TimeDelta::hours(1);
    with_pool!(database, write, pool => {
        sqlx::query(change).bind(past).execute(pool).await.map(drop)
    })
    .unwrap();
}

async fn keeps_sessions(access: &Access) {
    let (code, _) = access.code.create().unwrap();
    assert!(access.sign_in("wrong").await.unwrap().is_none());
    assert!(!access.was_used().await.unwrap());
    let new = access.sign_in(&code).await.unwrap().unwrap();
    assert!(access.sign_in(&code).await.unwrap().is_none());

    assert!(access.was_used().await.unwrap());
    assert_eq!(access.session("other").await.unwrap(), None);
    let found = access.session(&new.value).await.unwrap().unwrap();
    assert_eq!(found.csrf, new.of.csrf);
    assert_ne!(found.csrf, new.value);

    set(&access.database, "UPDATE sessions SET expires_at = $1").await;
    assert_eq!(access.session(&new.value).await.unwrap(), None);

    let (code, _) = access.code.create().unwrap();
    let new = access.sign_in(&code).await.unwrap().unwrap();
    access.sign_out(&new.value).await.unwrap();
    assert_eq!(access.session(&new.value).await.unwrap(), None);
}

async fn keeps_tokens(access: &Access) {
    let first = access.create_token("first", None).await.unwrap();
    // The ids of one millisecond have no order.
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    let later = Utc::now() + TimeDelta::hours(1);
    let second = access.create_token("second", Some(later)).await.unwrap();
    let id = access.token(&first.value).await.unwrap();
    assert_eq!(id.as_ref(), Some(&first.of.id));

    let all = access.tokens(None, 10).await.unwrap();
    let names: Vec<&str> = all.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["first", "second"]);
    assert!(all[0].last_used_at.is_some() && all[1].last_used_at.is_none());
    let rest = access.tokens(Some(&all[0].id), 1).await.unwrap();
    assert_eq!(rest[0].id, second.of.id);

    set(
        &access.database,
        "UPDATE tokens SET expires_at = $1 WHERE expires_at IS NOT NULL",
    )
    .await;
    assert_eq!(access.token(&second.value).await.unwrap(), None);
    assert!(access.revoke(&first.of.id).await.unwrap());
    assert!(!access.revoke(&first.of.id).await.unwrap());
    assert_eq!(access.token(&first.value).await.unwrap(), None);
}

/// What both databases have to do.
async fn knows_the_operator(place: Place) {
    let dir = tempfile::tempdir().unwrap();
    let database = Box::pin(place.open(&[])).await.unwrap();
    let access = Access::new(database, SignInCode::new(dir.path()));
    keeps_sessions(&access).await;
    keeps_tokens(&access).await;
    let record = Record {
        caller: "operator".into(),
        operation: "signOut",
        path: "/v1/auth/session".into(),
        status: 204,
    };
    access.record(record).await.unwrap();
    let last = access.records().await.pop().unwrap();
    assert_eq!((last.1.as_str(), last.3), ("signOut", 204));
    access.database.close().await;
}

#[tokio::test]
async fn sqlite_knows_the_operator() {
    knows_the_operator(Place::sqlite()).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_knows_the_operator() {
    knows_the_operator(Place::postgres("operators").await).await;
}

impl Access {
    /// What was recorded: caller, operation, path and status.
    pub async fn records(&self) -> Vec<(String, String, String, i32)> {
        const ALL: &str = "SELECT caller, operation, path, status FROM requests ORDER BY seq";
        with_pool!(&self.database, read, pool => sqlx::query_as(ALL).fetch_all(pool).await).unwrap()
    }
}
