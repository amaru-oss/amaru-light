//! What a handler gets of a request, checked against the contract.

use super::{Api, Failure};
use crate::domain::{Caller, Command, ExecutionState, Refusal};
use amaru_contracts::{Document, Error, Problems, signature};
use axum::{
    body::to_bytes,
    extract::{FromRequest, FromRequestParts, Path, Query, Request},
    http::{HeaderMap, header::CONTENT_TYPE, request::Parts},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::digest::{SHA256, digest};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

/// The largest body of a request. The largest texts are three of a role, with
/// 256 Ki characters each.
const BODY_LIMIT: usize = 4 * 1024 * 1024;

/// The largest body from someone who did not sign in: a code is short.
const OPEN_BODY_LIMIT: usize = 64 * 1024;

pub(super) fn invalid(message: impl Into<String>, problem: &str) -> Failure {
    Failure::Invalid(message.into(), Problems::from([problem.to_owned()]))
}

/// A name without the space around it, which has to leave something.
pub(super) fn named(name: &str) -> Result<&str, Failure> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid("a name is not blank", "pattern@/name"));
    }
    Ok(name)
}

/// The number that a page starts from, in a list that is in the order of one.
pub(super) fn number_in(page: &Page) -> Result<Option<i64>, Failure> {
    let number = page.after.as_deref().map(str::parse).transpose();
    number.map_err(|_| invalid("cursor is not a nextCursor of this list", "cursor"))
}

/// The body of a request that follows the schema of `T`.
#[derive(Debug)]
pub struct Body<T> {
    pub value: T,
    /// `None` when nobody had to sign in.
    command: Option<(String, [u8; 32])>,
}

impl<T> Body<T> {
    /// The command that this request is, for the operation with the id
    /// `operation`. Its body has to have an `idempotencyKey`.
    pub fn command(&self, operation: &'static str) -> Result<Command, Failure> {
        let command = self.command.clone();
        let command = command.ok_or_else(|| {
            Refusal::Failed("a command without an idempotencyKey or a caller".into())
        });
        let (key, digest) = command?;
        Ok(Command {
            operation,
            key,
            digest,
        })
    }
}

impl<T: Document + DeserializeOwned> FromRequest<Arc<Api>> for Body<T> {
    type Rejection = Failure;

    async fn from_request(request: Request, api: &Arc<Api>) -> Result<Self, Failure> {
        if !is_json(request.headers()) {
            return Err(invalid(
                "the Content-Type is not application/json",
                "type@/",
            ));
        }
        let path = request.uri().path().to_owned();
        let caller = request.extensions().get().map(Caller::name);
        let limit = caller.as_ref().map_or(OPEN_BODY_LIMIT, |_| BODY_LIMIT);
        let document = document(request, limit).await?;
        let key = document["idempotencyKey"].as_str().map(ToOwned::to_owned);
        let command = match (key, caller) {
            (Some(key), Some(by)) => Some((key, digest_of(&by, &path, &document)?)),
            _ => None,
        };
        let value = api.schemas.read(document).map_err(|e| match e {
            Error::Invalid(problems) => {
                Failure::Invalid(format!("the body does not follow {}", T::SCHEMA), problems)
            }
            other => Refusal::Failed(Box::new(other)).into(),
        })?;
        Ok(Self { value, command })
    }
}

/// The JSON of a request that has at most `limit` bytes.
async fn document(request: Request, limit: usize) -> Result<Value, Failure> {
    let body = to_bytes(request.into_body(), limit).await;
    let body = body.map_err(|_| {
        let message = format!("the body is not whole, or has more than {limit} bytes");
        invalid(message, "maxLength@/")
    })?;
    let document: Value = serde_json::from_slice(&body)
        .map_err(|e| invalid(format!("the body is not JSON: {e}"), "malformed"))?;
    if let Some(at) = nul(&document) {
        let message = "a text has a NUL, which cannot be stored";
        let at = if at.is_empty() { "/" } else { &at };
        return Err(invalid(message, &format!("pattern@{at}")));
    }
    Ok(document)
}

/// Where a text or a name of `document` has a NUL. PostgreSQL stores none, and
/// SQLite would.
///
/// The path is made only when there is one: this runs before anyone signed in,
/// and a path for each value of a large body would take all memory. The parser
/// limits how deep a document is.
fn nul(document: &Value) -> Option<String> {
    match document {
        Value::String(text) => text.contains('\0').then(String::new),
        Value::Array(items) => {
            let mut items = items.iter().enumerate();
            items.find_map(|(n, item)| nul(item).map(|at| format!("/{n}{at}")))
        }
        Value::Object(fields) if fields.keys().any(|key| key.contains('\0')) => Some(String::new()),
        Value::Object(fields) => {
            let mut fields = fields.iter();
            fields.find_map(|(key, value)| nul(value).map(|at| format!("/{key}{at}")))
        }
        _ => None,
    }
}

/// Of the caller and everything that they ask for. The order of the fields and the
/// space between them do not count.
///
/// It is kept for good and has no key, so it lets someone with a copy of the
/// database test guesses: a body with a secret must not become a command.
fn digest_of(caller: &str, path: &str, body: &Value) -> Result<[u8; 32], Failure> {
    let failed = |e| Refusal::Failed(Box::new(e));
    let body = signature::canonical(body).map_err(failed)?;
    let whole = [caller.as_bytes(), b"\n", path.as_bytes(), b"\n", &body].concat();
    let mut found = [0; 32];
    found.copy_from_slice(digest(&SHA256, &whole).as_ref());
    Ok(found)
}

/// A page of another origin cannot send this type without asking first.
fn is_json(headers: &HeaderMap) -> bool {
    let kind = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok());
    let kind = kind.and_then(|k| k.split(';').next()).unwrap_or_default();
    kind.trim().eq_ignore_ascii_case("application/json")
}

fn query(parts: &Parts) -> Result<HashMap<String, String>, Failure> {
    let query = Query::try_from_uri(&parts.uri);
    let query = query.map_err(|_| invalid("the query cannot be read", "malformed"))?;
    Ok(query.0)
}

/// Which part of a list the caller wants: at most `limit` items, those after
/// the one with the sort key `after`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub after: Option<String>,
    pub limit: usize,
}

impl Page {
    pub(super) const DEFAULT: usize = 50;
    pub(super) const MAX: usize = 200;

    /// How many to look up: one more than the page has, to know whether there
    /// is a next one.
    pub const fn look_up(&self) -> usize {
        self.limit + 1
    }

    /// Cut what was looked up to the page. The second part is `nextCursor`.
    pub fn cut<T>(&self, mut found: Vec<T>, key: impl Fn(&T) -> &str) -> (Vec<T>, Option<String>) {
        let more = found.len() > self.limit;
        found.truncate(self.limit);
        let last = found.last().filter(|_| more);
        let next = last.map(|item| URL_SAFE_NO_PAD.encode(key(item)));
        (found, next)
    }
}

impl<S: Sync> FromRequestParts<S> for Page {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Failure> {
        let query = query(parts)?;
        let limit = match query.get("limit").map(|limit| limit.parse()) {
            None => Self::DEFAULT,
            Some(Ok(limit @ 1..=Self::MAX)) => limit,
            Some(_) => {
                let message = format!("limit is a number from 1 to {}", Self::MAX);
                return Err(invalid(message, "limit"));
            }
        };
        let after = query.get("cursor").map(|c| {
            let key = URL_SAFE_NO_PAD.decode(c).ok();
            let key = key.and_then(|key| String::from_utf8(key).ok());
            // PostgreSQL refuses a NUL.
            let key = key.filter(|key| !key.contains('\0'));
            key.ok_or_else(|| invalid("cursor is not a nextCursor of this API", "cursor"))
        });
        let after = after.transpose()?;
        Ok(Self { after, limit })
    }
}

/// The id of a record in the path. Runtime makes them of hexadecimal digits, so
/// it has no record with another one. PostgreSQL would fail on a NUL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Id(pub String);

impl<S: Send + Sync> FromRequestParts<S> for Id {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let id = Path::<String>::from_request_parts(parts, state).await.ok();
        let id = id.filter(|Path(id)| id.chars().all(|c| c.is_ascii_hexdigit()));
        id.map(|Path(id)| Self(id))
            .ok_or_else(|| Refusal::NotFound.into())
    }
}

/// An id in the path that is a ULID: that of an operation or an Execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ulid(pub String);

impl<S: Send + Sync> FromRequestParts<S> for Ulid {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let id = Path::<String>::from_request_parts(parts, state).await.ok();
        let id = id.filter(|Path(id)| id.chars().all(|c| c.is_ascii_alphanumeric()));
        id.map(|Path(id)| Self(id))
            .ok_or_else(|| Refusal::NotFound.into())
    }
}

/// The id of an Execution and of one of its Steps in the path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepOf(pub String, pub String);

impl<S: Send + Sync> FromRequestParts<S> for StepOf {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let path = Path::<(String, String)>::from_request_parts(parts, state).await;
        let path = path.ok().map(|Path(path)| path);
        let path = path.filter(|(id, _)| id.chars().all(|c| c.is_ascii_alphanumeric()));
        path.map(|(id, step)| Self(id, step))
            .ok_or_else(|| Refusal::NotFound.into())
    }
}

/// `projectId` and `ticketId` in the query of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tickets {
    pub project: Option<String>,
    pub ticket: Option<String>,
}

impl<S: Sync> FromRequestParts<S> for Tickets {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Failure> {
        let mut query = query(parts)?;
        // PostgreSQL refuses a NUL.
        let mut id = |name| match query.remove(name) {
            Some(id) if id.contains('\0') => Err(invalid("this is no id", name)),
            id => Ok(id),
        };
        Ok(Self {
            project: id("projectId")?,
            ticket: id("ticketId")?,
        })
    }
}

/// Every `state` in the query of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct States(pub Vec<ExecutionState>);

impl<S: Sync> FromRequestParts<S> for States {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Failure> {
        let query = Query::<Vec<(String, String)>>::try_from_uri(&parts.uri);
        let query = query.map_err(|_| invalid("the query cannot be read", "malformed"))?;
        let given = query.0.into_iter().filter(|(name, _)| name == "state");
        let state = |(_, word): (_, String)| {
            let known = ExecutionState::ALL.into_iter();
            let found = known.into_iter().find(|one| one.as_str() == word);
            found.ok_or_else(|| invalid("there is no such state of an Execution", "state"))
        };
        Ok(Self(given.map(state).collect::<Result<_, _>>()?))
    }
}

/// `expectedRevision` in the query, for a request without a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision(pub i64);

impl<S: Sync> FromRequestParts<S> for Revision {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Failure> {
        let query = query(parts)?;
        let given = query.get("expectedRevision").and_then(|r| r.parse().ok());
        let given = given.filter(|revision| *revision >= 1).map(Self);
        given.ok_or_else(|| {
            let message = "expectedRevision has to be the revision that you read";
            invalid(message, "expectedRevision")
        })
    }
}
