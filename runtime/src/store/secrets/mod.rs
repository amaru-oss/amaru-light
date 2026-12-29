//! Secrets, sealed in the database with a key that is in a file.
//!
//! Each record names its key. That is what makes a change of the key safe to
//! interrupt: the file has both keys until no record needs the old one, and
//! the next start finishes what is left.

mod key;
#[cfg(test)]
mod tests;

use super::{Database, StoreError, database::with_pool, failed};
use crate::domain::{Answer, KeepsSecrets, SecretInfo, SecretName, SecretValue};
use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use key::{Key, KeyFile};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Secrets {
    database: Database,
    file: KeyFile,
    key: Key,
    /// Those of a change that was cut off, when nobody finished it.
    older: Vec<Key>,
}

impl Secrets {
    /// Open the secrets in `database` with the key in `file`. The first time,
    /// the file is made. When secrets are there and their key is not, this
    /// fails and changes nothing.
    pub async fn open(database: &Database, file: &Path) -> Result<Self> {
        let (mut secrets, keys) = Self::with_keys(database, file, KeyFile::create).await?;
        if keys.len() > 1 {
            secrets.finish_change(&keys).await?;
            secrets.older.clear();
        }
        Ok(secrets)
    }

    /// Like `open`, and change nothing: without a key file and without secrets,
    /// they get a key that is not kept.
    pub async fn look(database: &Database, file: &Path) -> Result<Self> {
        let (secrets, _) = Self::with_keys(database, file, |_| Key::random()).await?;
        Ok(secrets)
    }

    /// The secrets, and every key in the file. Without a file, `make` gives the
    /// key.
    async fn with_keys(
        database: &Database,
        file: &Path,
        make: fn(&KeyFile) -> Result<Key>,
    ) -> Result<(Self, Vec<Key>)> {
        let file = KeyFile::new(file);
        let used = keys_used(database).await?;
        let keys = match file.read()? {
            Some(keys) => keys,
            None if used.is_empty() => vec![make(&file)?],
            None => {
                return Err(lost(
                    &file,
                    "is missing, and the secrets in the database need it",
                ));
            }
        };
        if used.iter().any(|id| keys.iter().all(|k| k.id() != *id)) {
            return Err(lost(
                &file,
                "has another key than the secrets in the database",
            ));
        }
        let (key, older) = keys.split_first().context("the key file is empty")?;
        let secrets = Self {
            database: database.clone(),
            file,
            key: key.clone(),
            older: older.to_vec(),
        };
        Ok((secrets, keys))
    }

    pub async fn set(&self, name: &SecretName, value: &SecretValue) -> Result<SecretInfo> {
        const SET: &str = "INSERT INTO secrets (name, key_id, sealed, updated_at) \
            VALUES ($1, $2, $3, $4) ON CONFLICT (name) DO UPDATE SET \
            key_id = excluded.key_id, sealed = excluded.sealed, updated_at = excluded.updated_at";
        let sealed = self.key.seal(name, value)?;
        let updated_at = Utc::now();
        with_pool!(&self.database, write, pool => {
            let set = sqlx::query(SET).bind(name.as_str()).bind(self.key.id());
            let set = set.bind(sealed).bind(updated_at);
            set.execute(pool).await.map_err(StoreError::from)?;
        });
        Ok(SecretInfo {
            name: name.clone(),
            updated_at,
        })
    }

    /// Whether there was one to delete.
    pub async fn delete(&self, name: &SecretName) -> Result<bool> {
        let deleted = with_pool!(&self.database, write, pool => {
            let delete = sqlx::query("DELETE FROM secrets WHERE name = $1").bind(name.as_str());
            delete.execute(pool).await.map_err(StoreError::from)?.rows_affected()
        });
        Ok(deleted > 0)
    }

    /// Every secret, by name. Never a value.
    pub async fn list(&self) -> Result<Vec<SecretInfo>> {
        const LIST: &str = "SELECT name, updated_at FROM secrets ORDER BY name";
        let rows: Vec<(String, DateTime<Utc>)> = with_pool!(&self.database, read, pool => {
            sqlx::query_as(LIST).fetch_all(pool).await.map_err(StoreError::from)?
        });
        rows.into_iter()
            .map(|(name, updated_at)| {
                let name = stored_name(&name)?;
                Ok(SecretInfo { name, updated_at })
            })
            .collect()
    }

    /// The value of a secret, to deliver it to what may have it. No part of
    /// the API answers with it.
    pub async fn value(&self, name: &SecretName) -> Result<Option<SecretValue>> {
        const VALUE: &str = "SELECT key_id, sealed FROM secrets WHERE name = $1";
        let found: Option<(String, Vec<u8>)> = with_pool!(&self.database, read, pool => {
            let value = sqlx::query_as(VALUE).bind(name.as_str());
            value.fetch_optional(pool).await.map_err(StoreError::from)?
        });
        let open = |(id, sealed): (String, Vec<u8>)| {
            let older = self.older.iter().find(|key| key.id() == id);
            older.unwrap_or(&self.key).open(name, &sealed)
        };
        found.map(open).transpose()
    }

    /// Seal every secret with a new key and delete the old one. When one of
    /// them does not open, this fails before it changes anything: with two keys
    /// in the file, every start would try to finish the change, and fail too.
    pub async fn change_key(self) -> Result<Self> {
        self.all_open().await?;
        let keys = self.begin_change()?;
        self.finish_change(&keys).await?;
        let key = keys.first().context("no new key")?.clone();
        Ok(Self { key, ..self })
    }

    async fn all_open(&self) -> Result<()> {
        const ALL: &str = "SELECT name, sealed FROM secrets";
        let all: Vec<(String, Vec<u8>)> = with_pool!(&self.database, read, pool => {
            sqlx::query_as(ALL).fetch_all(pool).await.map_err(StoreError::from)?
        });
        for (name, sealed) in all {
            self.key.open(&stored_name(&name)?, &sealed)?;
        }
        Ok(())
    }

    /// From here on the new key is on the disk, next to the old one.
    fn begin_change(&self) -> Result<[Key; 2]> {
        let keys = [Key::random()?, self.key.clone()];
        self.file.replace(&keys)?;
        Ok(keys)
    }

    /// `keys` are those in the file, the new one first.
    async fn finish_change(&self, keys: &[Key]) -> Result<()> {
        Box::pin(seal_again(&self.database, keys)).await?;
        self.file.replace(&keys[..1])
    }

    /// Delete every secret, for when their key is lost. Returns how many.
    pub async fn forget_all(database: &Database) -> Result<u64> {
        let deleted = with_pool!(database, write, pool => {
            let delete = sqlx::query("DELETE FROM secrets").execute(pool);
            delete.await.map_err(StoreError::from)?.rows_affected()
        });
        Ok(deleted)
    }
}

impl KeepsSecrets for Secrets {
    fn list(&self) -> Answer<'_, Vec<SecretInfo>> {
        Box::pin(async move { Self::list(self).await.map_err(failed) })
    }

    fn set<'a>(&'a self, name: &'a SecretName, value: &'a SecretValue) -> Answer<'a, SecretInfo> {
        Box::pin(async move { Self::set(self, name, value).await.map_err(failed) })
    }

    fn delete<'a>(&'a self, name: &'a SecretName) -> Answer<'a, bool> {
        Box::pin(async move { Self::delete(self, name).await.map_err(failed) })
    }
}

/// The secrets cannot be opened, for the reason `what`, and what to do.
fn lost(file: &KeyFile, what: &str) -> anyhow::Error {
    anyhow!(
        "the key file {} {what}. Restore it from its backup. If the key is lost, `amaru-runtime \
         secrets forget-all --yes` deletes the secrets, and you can set them again",
        file.path().display()
    )
}

/// The ids of the keys that the records need.
async fn keys_used(database: &Database) -> Result<Vec<String>> {
    const USED: &str = "SELECT DISTINCT key_id FROM secrets";
    Ok(with_pool!(database, read, pool => {
        sqlx::query_scalar(USED).fetch_all(pool).await.map_err(StoreError::from)?
    }))
}

/// Seal every record with the first of `keys`: all of them, or none.
async fn seal_again(database: &Database, keys: &[Key]) -> Result<()> {
    const ALL: &str = "SELECT name, key_id, sealed FROM secrets";
    const SEAL: &str = "UPDATE secrets SET key_id = $1, sealed = $2 WHERE name = $3";
    let new = keys.first().context("no new key")?;
    with_pool!(database, write, pool => {
        let mut change = pool.begin().await.map_err(StoreError::from)?;
        let all: Vec<(String, String, Vec<u8>)> = sqlx::query_as(ALL)
            .fetch_all(&mut *change)
            .await
            .map_err(StoreError::from)?;
        for (name, id, sealed) in all {
            let name = stored_name(&name)?;
            let old = keys.iter().find(|k| k.id() == id).context("a record without its key")?;
            let sealed = new.seal(&name, &old.open(&name, &sealed)?)?;
            let seal = sqlx::query(SEAL).bind(new.id()).bind(sealed).bind(name.as_str());
            seal.execute(&mut *change).await.map_err(StoreError::from)?;
        }
        change.commit().await.map_err(StoreError::from)?;
    });
    Ok(())
}

fn stored_name(name: &str) -> Result<SecretName> {
    SecretName::new(name).with_context(|| format!("the database has a secret named {name:?}"))
}
