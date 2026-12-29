//! The database of Runtime: SQLite in the state folder, or PostgreSQL.
//!
//! Each has its own migrations in `runtime/migrations`, compiled into the
//! program. An applied migration never changes: a correction is a new one.

use super::{StateFolder, StoreError};
use crate::settings::DatabaseAddress;
use sqlx::{
    Pool, Postgres, Sqlite,
    migrate::Migrator,
    postgres::{PgConnectOptions, PgPoolOptions},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{
    cmp::Ordering, fs::OpenOptions, io, os::unix::fs::OpenOptionsExt, path::Path, time::Duration,
};

#[cfg(test)]
pub(super) mod tests;

static SQLITE: Migrator = sqlx::migrate!("migrations/sqlite");
static POSTGRES: Migrator = sqlx::migrate!("migrations/postgres");

/// The database file in the state folder.
const FILE: &str = "runtime.db";
/// How long to wait for a lock or a connection.
const PATIENCE: Duration = Duration::from_secs(5);

/// The database, with its schema up to date.
#[derive(Clone, Debug)]
pub enum Database {
    Sqlite {
        /// One connection, as SQLite has one writer at a time: writers wait
        /// here, not for a lock.
        write: Pool<Sqlite>,
        read: Pool<Sqlite>,
    },
    Postgres(Pool<Postgres>),
}

/// A database that was opened to look at it.
#[derive(Debug)]
pub enum Looked {
    /// The first start makes it.
    New,
    /// The next start brings its schema up to date.
    Old,
    Ready(Database),
}

impl Database {
    /// Open the SQLite database in the state folder `folder` to look at it, also
    /// while Runtime uses it. This changes nothing.
    pub async fn look_at_sqlite(folder: &Path) -> Result<Looked, StoreError> {
        Self::look_at_file(&folder.join(FILE), &SQLITE).await
    }

    async fn look_at_file(file: &Path, migrations: &Migrator) -> Result<Looked, StoreError> {
        if !file.try_exists().map_err(sqlx::Error::Io)? {
            return Ok(Looked::New);
        }
        let options = SqliteConnectOptions::new()
            .filename(file)
            .read_only(true)
            .busy_timeout(PATIENCE);
        let read = SqlitePoolOptions::new().connect_with(options).await?;
        let write = read.clone();
        Self::Sqlite { write, read }.looked(migrations).await
    }

    /// Open the PostgreSQL database at `address` to look at it. This changes
    /// nothing.
    pub async fn look_at_postgres(address: &DatabaseAddress) -> Result<Looked, StoreError> {
        Box::pin(Self::look_at_server(address.options(), &POSTGRES)).await
    }

    async fn look_at_server(
        options: &PgConnectOptions,
        migrations: &Migrator,
    ) -> Result<Looked, StoreError> {
        let pool = PgPoolOptions::new().acquire_timeout(PATIENCE);
        let pool = Box::pin(pool.connect_with(options.clone())).await?;
        Self::Postgres(pool).looked(migrations).await
    }

    async fn looked(self, migrations: &Migrator) -> Result<Looked, StoreError> {
        const SQLITE: &str = "SELECT count(*) FROM sqlite_master WHERE name = '_sqlx_migrations'";
        const POSTGRES: &str = "SELECT count(*) FROM pg_tables \
            WHERE tablename = '_sqlx_migrations' AND schemaname = current_schema()";
        let made: i64 = match &self {
            Self::Sqlite { read, .. } => sqlx::query_scalar(SQLITE).fetch_one(read).await?,
            Self::Postgres(pool) => sqlx::query_scalar(POSTGRES).fetch_one(pool).await?,
        };
        if made == 0 {
            return Ok(Looked::New);
        }
        let (found, known) = (self.schema_version().await?, latest(migrations));
        match found.cmp(&known) {
            Ordering::Less => Ok(Looked::Old),
            Ordering::Equal => Ok(Looked::Ready(self)),
            Ordering::Greater => Err(StoreError::NewerSchema { found, known }),
        }
    }

    /// Open the SQLite database in `folder`, and make it when it is not
    /// there. The lock that `folder` holds is what lets one process migrate
    /// it: SQLx takes no lock of its own for SQLite.
    pub async fn sqlite(folder: &StateFolder) -> Result<Self, StoreError> {
        Self::sqlite_with(&folder.path().join(FILE), &SQLITE).await
    }

    async fn sqlite_with(file: &Path, migrations: &Migrator) -> Result<Self, StoreError> {
        make_private(file).map_err(sqlx::Error::Io)?;
        let options = SqliteConnectOptions::new()
            .filename(file)
            .journal_mode(SqliteJournalMode::Wal)
            // A change is on the disk before its effect starts, also when
            // the power goes.
            .synchronous(SqliteSynchronous::Full)
            .foreign_keys(true)
            .busy_timeout(PATIENCE);
        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options.clone())
            .await?;
        let migrated = migrations.run(&write).await;
        migrated.map_err(|e| StoreError::migrating(e, latest(migrations)))?;
        let read = SqlitePoolOptions::new().connect_lazy_with(options.read_only(true));
        Ok(Self::Sqlite { write, read })
    }

    /// Open the PostgreSQL database at `address`, which has to exist. An
    /// advisory lock lets one process at a time migrate it.
    pub async fn postgres(address: &DatabaseAddress) -> Result<Self, StoreError> {
        Box::pin(Self::postgres_with(address.options(), &POSTGRES)).await
    }

    async fn postgres_with(
        options: &PgConnectOptions,
        migrations: &Migrator,
    ) -> Result<Self, StoreError> {
        let pool = PgPoolOptions::new().acquire_timeout(PATIENCE);
        let pool = Box::pin(pool.connect_with(options.clone())).await?;
        let migrated = migrations.run(&pool).await;
        migrated.map_err(|e| StoreError::migrating(e, latest(migrations)))?;
        Ok(Self::Postgres(pool))
    }

    /// The number of the last migration that was applied.
    pub async fn schema_version(&self) -> Result<i64, StoreError> {
        const LAST: &str = "SELECT coalesce(max(version), 0) FROM _sqlx_migrations";
        let version = match self {
            Self::Sqlite { read, .. } => sqlx::query_scalar(LAST).fetch_one(read).await,
            Self::Postgres(pool) => sqlx::query_scalar(LAST).fetch_one(pool).await,
        };
        Ok(version?)
    }

    /// Close every connection. SQLite then folds its log into the file.
    pub async fn close(&self) {
        match self {
            Self::Sqlite { write, read } => {
                // The writer last: only it can fold the log.
                read.close().await;
                write.close().await;
            }
            Self::Postgres(pool) => pool.close().await,
        }
    }
}

/// Do the same with the pool of either database. For SQLite, `read` or `write`
/// says which one.
macro_rules! with_pool {
    ($database:expr, $side:ident, $pool:ident => $body:expr) => {
        match $database {
            $crate::store::Database::Sqlite { $side: $pool, .. } => $body,
            $crate::store::Database::Postgres($pool) => $body,
        }
    };
}
pub(super) use with_pool;

/// Make `file` for its owner only, when it is not there. SQLite gives the
/// files next to it the same rights.
fn make_private(file: &Path) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(file)
        .map(drop)
}

fn latest(migrations: &Migrator) -> i64 {
    migrations.iter().map(|m| m.version).max().unwrap_or(0)
}
