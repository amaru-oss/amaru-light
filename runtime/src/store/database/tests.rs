use super::*;
use sqlx::{
    AssertSqlSafe, Executor as _, SqlStr,
    migrate::{Migration, MigrationType},
};
use std::{borrow::Cow, path::PathBuf, process::Stdio, time::Instant};
use tempfile::TempDir;

/// The migrations of the program, and then `more`.
fn with(base: &Migrator, more: &[(i64, &'static str)]) -> Migrator {
    let added = more.iter().map(|(version, sql)| {
        let sql = SqlStr::from_static(sql);
        Migration::new(
            *version,
            Cow::Borrowed("test"),
            MigrationType::Simple,
            sql,
            false,
        )
    });
    let mut all = Migrator::DEFAULT;
    all.migrations = base.iter().cloned().chain(added).collect();
    all
}

/// A new, empty database of either kind.
pub(in crate::store) enum Place {
    Sqlite(TempDir),
    Postgres(Box<PgConnectOptions>),
}

impl Place {
    pub(in crate::store) fn sqlite() -> Self {
        Self::Sqlite(tempfile::tempdir().unwrap())
    }

    /// A database of its own on the server at `AMARU_TEST_POSTGRES`.
    pub(in crate::store) async fn postgres(name: &str) -> Self {
        let url = std::env::var("AMARU_TEST_POSTGRES").expect("AMARU_TEST_POSTGRES");
        let server: PgConnectOptions = url.parse().unwrap();
        let pool = Box::pin(PgPoolOptions::new().connect_with(server.clone()));
        let pool = pool.await.unwrap();
        let name = format!("amaru_test_{name}");
        for sql in [
            format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
            format!("CREATE DATABASE {name}"),
        ] {
            pool.execute(AssertSqlSafe(sql)).await.unwrap();
        }
        Self::Postgres(Box::new(server.database(&name)))
    }

    pub(in crate::store) async fn open(
        &self,
        more: &[(i64, &'static str)],
    ) -> Result<Database, StoreError> {
        match self {
            Self::Sqlite(dir) => {
                Database::sqlite_with(&dir.path().join(FILE), &with(&SQLITE, more)).await
            }
            Self::Postgres(options) => {
                Box::pin(Database::postgres_with(options, &with(&POSTGRES, more))).await
            }
        }
    }

    /// Look at the database with `more` migrations than there are.
    async fn look(&self, more: &[(i64, &'static str)]) -> Result<Looked, StoreError> {
        match self {
            Self::Sqlite(folder) => {
                let file = folder.path().join(FILE);
                Box::pin(Database::look_at_file(&file, &with(&SQLITE, more))).await
            }
            Self::Postgres(options) => {
                Box::pin(Database::look_at_server(options, &with(&POSTGRES, more))).await
            }
        }
    }
}

/// A look says what the next start would do, and does not do it.
async fn is_looked_at_without_a_change(place: Place) {
    for _ in 0..2 {
        let found = place.look(&[]).await.unwrap();
        assert!(matches!(found, Looked::New), "{found:?}");
    }
    place.open(&[]).await.unwrap().close().await;
    let known = latest(&SQLITE);
    let more = (known + 1, "CREATE TABLE added (id INTEGER)");
    for _ in 0..2 {
        let found = place.look(&[more]).await.unwrap();
        assert!(matches!(found, Looked::Old), "{found:?}");
    }
    let found = place.look(&[]).await.unwrap();
    assert!(matches!(found, Looked::Ready(_)), "{found:?}");
    drop(found);
    place.open(&[more]).await.unwrap().close().await;
    let refused = place.look(&[]).await.unwrap_err();
    assert!(matches!(refused, StoreError::NewerSchema { found, .. } if found == known + 1));
}

/// What both databases have to do.
async fn keeps_its_schema(place: Place) {
    // Nothing is there: it is made without a separate step.
    let db = place.open(&[]).await.unwrap();
    let first = db.schema_version().await.unwrap();
    assert_eq!(first, latest(&SQLITE));
    db.close().await;

    // The same again changes nothing, and a new migration is applied.
    let added = (first + 1, "CREATE TABLE added (id INTEGER)");
    place.open(&[]).await.unwrap().close().await;
    let db = place.open(&[added]).await.unwrap();
    assert_eq!(db.schema_version().await.unwrap(), first + 1);
    db.close().await;

    let refused = place.open(&[]).await.unwrap_err();
    let newer = matches!(refused, StoreError::NewerSchema { found, known }
        if (found, known) == (first + 1, first));
    assert!(newer, "{refused:?}");

    let edited = (first + 1, "CREATE TABLE added (id INTEGER, name TEXT)");
    let refused = place.open(&[edited]).await.unwrap_err();
    let changed = matches!(refused, StoreError::ChangedMigration(v) if v == first + 1);
    assert!(changed, "{refused:?}");
}

/// A migration that fails half way leaves nothing behind.
async fn applies_a_migration_whole(place: Place) {
    let next = latest(&SQLITE) + 1;
    let half = "CREATE TABLE half (id INTEGER); SELECT * FROM nowhere";
    let refused = place.open(&[(next, half)]).await.unwrap_err();
    assert!(matches!(refused, StoreError::Migration(_)), "{refused:?}");
    let whole = (next, "CREATE TABLE half (id INTEGER)");
    let db = place.open(&[whole]).await.unwrap();
    assert_eq!(db.schema_version().await.unwrap(), next);
    db.close().await;
}

#[tokio::test]
async fn sqlite_is_looked_at_without_a_change() {
    is_looked_at_without_a_change(Place::sqlite()).await;
}

#[test]
fn both_databases_have_the_same_migrations() {
    let of = |all: &Migrator| -> Vec<(i64, String)> {
        let names = all.iter().map(|m| (m.version, m.description.to_string()));
        names.collect()
    };
    assert_eq!(of(&SQLITE), of(&POSTGRES));
}

#[tokio::test]
async fn sqlite_keeps_its_schema() {
    keeps_its_schema(Place::sqlite()).await;
    applies_a_migration_whole(Place::sqlite()).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_its_schema() {
    keeps_its_schema(Place::postgres("schema").await).await;
    is_looked_at_without_a_change(Place::postgres("look").await).await;
    applies_a_migration_whole(Place::postgres("half").await).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn two_starts_at_once_migrate_postgres_once() {
    let place = Place::postgres("twice").await;
    // Fails when it runs twice, and takes long enough for both to be there.
    let next = latest(&POSTGRES) + 1;
    let slow = [(next, "CREATE TABLE once (id INTEGER); SELECT pg_sleep(0.3)")];
    let (one, two) = tokio::join!(place.open(&slow), place.open(&slow));
    assert_eq!(one.unwrap().schema_version().await.unwrap(), next);
    assert_eq!(two.unwrap().schema_version().await.unwrap(), next);
}

#[tokio::test]
async fn sqlite_is_private_and_has_a_log_and_a_reader_that_cannot_write() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::sqlite();
    let db = place.open(&[]).await.unwrap();
    let Database::Sqlite { write, read } = &db else {
        unreachable!()
    };
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(write)
        .await
        .unwrap();
    assert_eq!(mode, "wal");
    let sql = "DELETE FROM installation";
    read.execute(sql).await.unwrap_err();
    let made: i64 = sqlx::query_scalar("SELECT count(*) FROM installation")
        .fetch_one(read)
        .await
        .unwrap();
    assert_eq!(made, 1);
    let Place::Sqlite(dir) = &place else {
        unreachable!()
    };
    for entry in dir.path().read_dir().unwrap() {
        let entry = entry.unwrap();
        let mode = entry.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{:?}", entry.file_name());
    }
}

#[tokio::test]
async fn a_busy_database_and_a_full_disk_are_named() {
    let place = Place::sqlite();
    let Database::Sqlite { write, .. } = place.open(&[]).await.unwrap() else {
        unreachable!()
    };
    let mut held = write.acquire().await.unwrap();
    // As a disk that has no page left.
    held.execute("PRAGMA max_page_count = 1").await.unwrap();
    let fill = "CREATE TABLE big AS WITH RECURSIVE n(x) AS \
        (SELECT 1 UNION ALL SELECT x + 1 FROM n LIMIT 9999) SELECT x FROM n";
    let full = StoreError::from(held.execute(fill).await.unwrap_err());
    assert!(matches!(full, StoreError::DiskFull(_)), "{full:?}");

    held.execute("BEGIN IMMEDIATE").await.unwrap();
    let Place::Sqlite(dir) = &place else {
        unreachable!()
    };
    let options = SqliteConnectOptions::new()
        .filename(dir.path().join(FILE))
        .busy_timeout(Duration::from_millis(10));
    let other = SqlitePoolOptions::new().connect_with(options).await;
    let refused = other.unwrap().execute("BEGIN IMMEDIATE").await;
    let busy = StoreError::from(refused.unwrap_err());
    assert!(matches!(busy, StoreError::Busy(_)), "{busy:?}");
}

/// The folder in which `a_migration_without_an_end` works.
const ENDLESS: &str = "AMARU_TEST_ENDLESS_MIGRATION";
const ADDED: &str = "CREATE TABLE numbers (x INTEGER)";

/// Not a test: the process that the next test kills.
#[tokio::test]
#[ignore = "started by a_kill_during_a_migration_leaves_the_old_schema"]
async fn a_migration_without_an_end() {
    let Some(folder) = std::env::var_os(ENDLESS) else {
        return;
    };
    let endless = "CREATE TABLE numbers (x INTEGER); INSERT INTO numbers WITH RECURSIVE \
        n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x FROM n";
    let file = PathBuf::from(folder).join(FILE);
    let next = latest(&SQLITE) + 1;
    let _ = Database::sqlite_with(&file, &with(&SQLITE, &[(next, endless)])).await;
}

#[tokio::test]
async fn a_kill_during_a_migration_leaves_the_old_schema() {
    let place = Place::sqlite();
    place.open(&[]).await.unwrap().close().await;
    let Place::Sqlite(dir) = &place else {
        unreachable!()
    };
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact"])
        .arg("store::database::tests::a_migration_without_an_end")
        .env(ENDLESS, dir.path())
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    // Rows of the open transaction have reached the disk.
    let log = dir.path().join(format!("{FILE}-wal"));
    let start = Instant::now();
    while log.metadata().map_or(0, |m| m.len()) < 1_000_000 {
        assert!(start.elapsed() < Duration::from_secs(30), "no migration");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    child.kill().await.unwrap();

    let db = place.open(&[]).await.unwrap();
    assert_eq!(db.schema_version().await.unwrap(), latest(&SQLITE));
    db.close().await;
    // Its table is not there either: the migration can be applied.
    let next = latest(&SQLITE) + 1;
    let db = place.open(&[(next, ADDED)]).await.unwrap();
    assert_eq!(db.schema_version().await.unwrap(), next);
}
