//! The one local operator of an installation: how a browser or a script proves
//! to act for them, and what was done in their name.

use super::Refusal;
use chrono::{DateTime, Utc};
use std::pin::Pin;

/// Who sent a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The operator, in a browser.
    Session(Session),
    /// A script, with the token that has this id.
    Token(String),
}

impl Caller {
    /// As it is recorded. All sessions are the operator.
    pub fn name(&self) -> String {
        match self {
            Self::Session(_) => "operator".to_owned(),
            Self::Token(id) => format!("token:{id}"),
        }
    }
}

/// A browser that is signed in. Its cookie is not here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub csrf: String,
    pub until: DateTime<Utc>,
}

/// What anyone who is signed in may know about a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub id: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub until: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
}

/// A credential that was just made. This is the only time that it is known: it
/// is stored as a hash.
#[derive(Clone)]
pub struct New<T> {
    pub value: String,
    pub of: T,
}

/// A request that asked for a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub caller: String,
    /// The `operationId` of the contract.
    pub operation: &'static str,
    pub path: String,
    pub status: u16,
}

pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, Refusal>> + Send + 'a>>;

/// Keeps who may act for the operator.
pub trait Operators: Send + Sync {
    /// Use up the sign-in code, and record it; `None` when it is not the right one.
    fn sign_in<'a>(&'a self, code: &'a str) -> Answer<'a, Option<New<Session>>>;
    /// The session with this cookie, when it has not ended.
    fn session<'a>(&'a self, cookie: &'a str) -> Answer<'a, Option<Session>>;
    fn sign_out<'a>(&'a self, cookie: &'a str) -> Answer<'a, ()>;
    /// The id of the token with this value, when it has not ended.
    fn token<'a>(&'a self, value: &'a str) -> Answer<'a, Option<String>>;
    fn create_token<'a>(
        &'a self,
        name: &'a str,
        until: Option<DateTime<Utc>>,
    ) -> Answer<'a, New<Token>>;
    /// Up to `limit` tokens after the one with the id `after`, the oldest first.
    fn tokens<'a>(&'a self, after: Option<&'a str>, limit: usize) -> Answer<'a, Vec<Token>>;
    /// Whether there was one to revoke.
    fn revoke<'a>(&'a self, id: &'a str) -> Answer<'a, bool>;
    fn record(&self, record: Record) -> Answer<'_, ()>;
}
