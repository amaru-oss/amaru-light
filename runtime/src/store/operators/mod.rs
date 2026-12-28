//! The sessions and tokens that act for the operator, and what they changed.

mod code;
#[cfg(test)]
mod tests;

use super::{
    Database, StoreError,
    database::with_pool,
    random::{credential, hash, hex, random},
};
use crate::domain::{Answer, New, Operators, Record, Refusal, Session, Token};
use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};
use tokio::task::spawn_blocking;

pub use code::SignInCode;

const SESSION_LIFE: TimeDelta = TimeDelta::days(30);
/// How old the time of a token's last use may get. It keeps most requests from
/// writing.
const USE_STEP: TimeDelta = TimeDelta::minutes(1);

type TokenRow = (
    String,
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

#[derive(Clone, Debug)]
pub struct Access {
    database: Database,
    code: SignInCode,
}

impl Access {
    pub const fn new(database: Database, code: SignInCode) -> Self {
        Self { database, code }
    }

    /// Whether anyone ever signed in. Until then the start shows a code, so the
    /// first of these records has to stay when old ones are deleted.
    pub async fn was_used(&self) -> Result<bool> {
        const FIND: &str = "SELECT count(*) FROM requests WHERE operation = 'signIn'";
        let found: i64 = with_pool!(&self.database, read, pool => {
            let find = sqlx::query_scalar(FIND);
            find.fetch_one(pool).await.map_err(StoreError::from)?
        });
        Ok(found > 0)
    }

    /// A new session, and the record that someone signed in: both or neither.
    async fn new_session(&self) -> Result<New<Session>> {
        const ENDED: &str = "DELETE FROM sessions WHERE expires_at <= $1";
        const ADD: &str = "INSERT INTO sessions (hash, created_at, expires_at) VALUES ($1, $2, $3)";
        const KEEP: &str = "INSERT INTO requests (at, caller, operation, path, status) \
            VALUES ($1, 'operator', 'signIn', '/v1/auth/session', 201)";
        let value = credential()?;
        let now = Utc::now();
        let until = now + SESSION_LIFE;
        with_pool!(&self.database, write, pool => {
            let mut change = pool.begin().await.map_err(StoreError::from)?;
            let ended = sqlx::query(ENDED).bind(now).execute(&mut *change).await;
            ended.map_err(StoreError::from)?;
            let add = sqlx::query(ADD).bind(hash(&value)).bind(now).bind(until);
            add.execute(&mut *change).await.map_err(StoreError::from)?;
            let keep = sqlx::query(KEEP).bind(now).execute(&mut *change).await;
            keep.map_err(StoreError::from)?;
            change.commit().await.map_err(StoreError::from)?;
        });
        let csrf = csrf(&value);
        Ok(New {
            value,
            of: Session { csrf, until },
        })
    }

    async fn find_session(&self, cookie: &str) -> Result<Option<Session>> {
        const FIND: &str = "SELECT expires_at FROM sessions WHERE hash = $1";
        let until: Option<DateTime<Utc>> = with_pool!(&self.database, read, pool => {
            let find = sqlx::query_scalar(FIND).bind(hash(cookie));
            find.fetch_optional(pool).await.map_err(StoreError::from)?
        });
        let until = until.filter(|until| *until > Utc::now());
        Ok(until.map(|until| Session {
            csrf: csrf(cookie),
            until,
        }))
    }

    async fn end_session(&self, cookie: &str) -> Result<()> {
        const END: &str = "DELETE FROM sessions WHERE hash = $1";
        with_pool!(&self.database, write, pool => {
            let end = sqlx::query(END).bind(hash(cookie)).execute(pool).await;
            end.map_err(StoreError::from)?;
        });
        Ok(())
    }

    async fn find_token(&self, value: &str) -> Result<Option<String>> {
        const FIND: &str = "SELECT id, name, created_at, expires_at, last_used_at \
            FROM tokens WHERE hash = $1";
        const USED: &str = "UPDATE tokens SET last_used_at = $1 WHERE id = $2";
        let row: Option<TokenRow> = with_pool!(&self.database, read, pool => {
            let find = sqlx::query_as(FIND).bind(hash(value));
            find.fetch_optional(pool).await.map_err(StoreError::from)?
        });
        let now = Utc::now();
        let token = row.map(token).filter(|t| t.until.is_none_or(|u| u > now));
        let Some(token) = token else { return Ok(None) };
        if token.last_used_at.is_none_or(|at| now - at > USE_STEP) {
            with_pool!(&self.database, write, pool => {
                let used = sqlx::query(USED).bind(now).bind(&token.id).execute(pool).await;
                used.map_err(StoreError::from)?;
            });
        }
        Ok(Some(token.id))
    }

    async fn new_token(&self, name: &str, until: Option<DateTime<Utc>>) -> Result<New<Token>> {
        const ADD: &str = "INSERT INTO tokens (id, name, hash, created_at, expires_at) \
            VALUES ($1, $2, $3, $4, $5)";
        let now = Utc::now();
        // The prefix lets a scan for leaked secrets find it.
        let value = format!("amr_{}", credential()?);
        let token = Token {
            id: format!("{:012x}{}", now.timestamp_millis(), hex(&random::<8>()?)),
            name: name.to_owned(),
            created_at: now,
            until,
            last_used_at: None,
        };
        with_pool!(&self.database, write, pool => {
            let add = sqlx::query(ADD).bind(&token.id).bind(name).bind(hash(&value));
            let add = add.bind(now).bind(until).execute(pool).await;
            add.map_err(StoreError::from)?;
        });
        Ok(New { value, of: token })
    }

    async fn list_tokens(&self, after: Option<&str>, limit: usize) -> Result<Vec<Token>> {
        const LIST: &str = "SELECT id, name, created_at, expires_at, last_used_at \
            FROM tokens WHERE id > $1 ORDER BY id LIMIT $2";
        let limit = i64::try_from(limit)?;
        let rows: Vec<TokenRow> = with_pool!(&self.database, read, pool => {
            let list = sqlx::query_as(LIST).bind(after.unwrap_or_default()).bind(limit);
            list.fetch_all(pool).await.map_err(StoreError::from)?
        });
        Ok(rows.into_iter().map(token).collect())
    }

    async fn delete_token(&self, id: &str) -> Result<bool> {
        let deleted = with_pool!(&self.database, write, pool => {
            let delete = sqlx::query("DELETE FROM tokens WHERE id = $1").bind(id);
            delete.execute(pool).await.map_err(StoreError::from)?.rows_affected()
        });
        Ok(deleted > 0)
    }

    async fn keep(&self, record: &Record) -> Result<()> {
        const KEEP: &str = "INSERT INTO requests (at, caller, operation, path, status) \
            VALUES ($1, $2, $3, $4, $5)";
        with_pool!(&self.database, write, pool => {
            let keep = sqlx::query(KEEP).bind(Utc::now()).bind(&record.caller);
            let keep = keep.bind(record.operation).bind(&record.path);
            let keep = keep.bind(i32::from(record.status)).execute(pool).await;
            keep.map_err(StoreError::from)?;
        });
        Ok(())
    }
}

/// Made from the cookie, which a page cannot read, so nothing has to keep it.
fn csrf(cookie: &str) -> String {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    URL_SAFE_NO_PAD.encode(hash(&format!("amaru-runtime csrf\0{cookie}")))
}

fn token((id, name, created_at, until, last_used_at): TokenRow) -> Token {
    Token {
        id,
        name,
        created_at,
        until,
        last_used_at,
    }
}

fn failed(error: anyhow::Error) -> Refusal {
    Refusal::Failed(error.into())
}

impl Operators for Access {
    fn sign_in<'a>(&'a self, code: &'a str) -> Answer<'a, Option<New<Session>>> {
        Box::pin(async move {
            let (place, code) = (self.code.clone(), code.to_owned());
            let taken = spawn_blocking(move || place.take(&code)).await;
            let taken = taken.map_err(|e| Refusal::Failed(Box::new(e)))?;
            if !taken.map_err(failed)? {
                return Ok(None);
            }
            self.new_session().await.map(Some).map_err(failed)
        })
    }

    fn session<'a>(&'a self, cookie: &'a str) -> Answer<'a, Option<Session>> {
        Box::pin(async move { self.find_session(cookie).await.map_err(failed) })
    }

    fn sign_out<'a>(&'a self, cookie: &'a str) -> Answer<'a, ()> {
        Box::pin(async move { self.end_session(cookie).await.map_err(failed) })
    }

    fn token<'a>(&'a self, value: &'a str) -> Answer<'a, Option<String>> {
        Box::pin(async move { self.find_token(value).await.map_err(failed) })
    }

    fn create_token<'a>(
        &'a self,
        name: &'a str,
        until: Option<DateTime<Utc>>,
    ) -> Answer<'a, New<Token>> {
        Box::pin(async move { self.new_token(name, until).await.map_err(failed) })
    }

    fn tokens<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Token>> {
        Box::pin(async move { self.list_tokens(after, limit).await.map_err(failed) })
    }

    fn revoke<'a>(&'a self, id: &'a str) -> Answer<'a, bool> {
        Box::pin(async move { self.delete_token(id).await.map_err(failed) })
    }

    fn record(&self, record: Record) -> Answer<'_, ()> {
        Box::pin(async move { self.keep(&record).await.map_err(failed) })
    }
}
