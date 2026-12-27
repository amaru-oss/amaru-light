//! Why the store failed, with the cases a person can act on by name.

use sqlx::{error::DatabaseError, migrate::MigrateError};
use std::fmt;

#[derive(Debug)]
pub enum StoreError {
    /// Another connection held the database for too long.
    Busy(sqlx::Error),
    DiskFull(sqlx::Error),
    /// The server did not answer, or all connections stayed in use.
    NoConnection,
    /// A newer amaru-runtime changed the schema. `found` is the first migration
    /// that this program does not know: there can be later ones.
    NewerSchema {
        found: i64,
        known: i64,
    },
    /// A migration that was applied is not the one in this program.
    ChangedMigration(i64),
    Migration(MigrateError),
    Other(sqlx::Error),
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        if matches!(error, sqlx::Error::PoolTimedOut) {
            return Self::NoConnection;
        }
        let code = error.as_database_error().and_then(DatabaseError::code);
        // SQLite gives extended codes: the low byte is the kind of error.
        // PostgreSQL's codes have five characters.
        let sqlite = code.as_deref().filter(|c| c.len() != 5);
        let kind = sqlite.and_then(|c| c.parse::<i32>().ok()).map(|c| c & 0xff);
        match (kind, code.as_deref()) {
            // SQLITE_BUSY and SQLITE_LOCKED; lock_not_available.
            (Some(5 | 6), _) | (_, Some("55P03")) => Self::Busy(error),
            // SQLITE_FULL; disk_full.
            (Some(13), _) | (_, Some("53100")) => Self::DiskFull(error),
            _ => Self::Other(error),
        }
    }
}

impl StoreError {
    /// What a migration failed with, when `known` is the last one there is.
    pub(super) fn migrating(error: MigrateError, known: i64) -> Self {
        match error {
            MigrateError::VersionMissing(found) if found > known => {
                Self::NewerSchema { found, known }
            }
            MigrateError::VersionMissing(version) | MigrateError::VersionMismatch(version) => {
                Self::ChangedMigration(version)
            }
            MigrateError::Execute(e) => e.into(),
            MigrateError::ExecuteMigration(e, version) => match e.into() {
                Self::Other(e) => Self::Migration(MigrateError::ExecuteMigration(e, version)),
                named => named,
            },
            other => Self::Migration(other),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy(e) => write!(f, "the database is busy, another program uses it: {e}"),
            Self::DiskFull(e) => write!(f, "the disk of the database is full: {e}"),
            Self::NoConnection => write!(f, "got no connection to the database in time"),
            Self::NewerSchema { found, known } => write!(
                f,
                "a newer amaru-runtime changed the database (its schema is {found} or later, this \
                 program knows {known}); start the newest version that used it, or restore the \
                 backup made before the upgrade"
            ),
            Self::ChangedMigration(version) => write!(
                f,
                "migration {version} of the database is not the one in this program; use an \
                 official build, or restore a backup"
            ),
            Self::Migration(e) => write!(f, "cannot bring the database up to date: {e}"),
            Self::Other(e) => write!(f, "the database failed: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}
