//! Signing in with a code, and the tokens for scripts.

use super::{
    Api, Body, Failure, Id, Page,
    gate::{self, COOKIE},
    request::invalid,
};
use crate::domain::{Caller, New, Refusal, Session, Token};
use amaru_contracts::types::{
    BrowserSession, RuntimeCreateOperatorToken, RuntimeNewOperatorToken, RuntimeOperatorToken,
    RuntimeOperatorTokenList, RuntimeSignIn, Timestamp,
};
use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, HeaderName, StatusCode, header},
    response::{AppendHeaders, IntoResponse, Response},
};
use chrono::{DateTime, SecondsFormat, Utc};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// How many wrong codes there may be in one `WINDOW`, from all callers.
const TRIES: u32 = 10;
const WINDOW: Duration = Duration::from_secs(60);

/// The codes that were tried since the start of the window.
#[derive(Debug, Default)]
pub struct Tries(Mutex<Option<(Instant, u32)>>);

impl Tries {
    /// Count one try before it is made, so that many at once count too.
    fn begin(&self, now: Instant) -> Result<(), Failure> {
        let mut tries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (start, count) = tries
            .filter(|(start, _)| now.duration_since(*start) < WINDOW)
            .unwrap_or((now, 0));
        if count >= TRIES {
            return Err(Failure::RateLimited);
        }
        *tries = Some((start, count + 1));
        drop(tries);
        Ok(())
    }

    fn forget(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

pub(super) fn time(at: DateTime<Utc>) -> Timestamp {
    at.to_rfc3339_opts(SecondsFormat::Millis, true).into()
}

fn session(session: &Session) -> Json<BrowserSession> {
    Json(BrowserSession {
        csrf_token: session.csrf.clone(),
        expires_at: time(session.until),
    })
}

type SetCookie = AppendHeaders<[(HeaderName, String); 1]>;

/// The header that sets the cookie to `value`, or ends it with `life` 0.
fn set_cookie(value: &str, life: i64, headers: &HeaderMap) -> SetCookie {
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    let secure = origin.is_some_and(|o| o.starts_with("https://"));
    let secure = if secure { "; Secure" } else { "" };
    let cookie =
        format!("{COOKIE}={value}; HttpOnly; SameSite=Strict; Path=/; Max-Age={life}{secure}");
    AppendHeaders([(header::SET_COOKIE, cookie)])
}

pub async fn sign_in(
    State(api): State<Arc<Api>>,
    headers: HeaderMap,
    body: Body<RuntimeSignIn>,
) -> Result<Response, Failure> {
    api.tries.begin(Instant::now())?;
    // A caller that hangs up does not use up the code without a session, and
    // the log has why there is none.
    let own = Arc::clone(&api);
    let sign_in = async move {
        let new = new_session(&own, &headers, &body.value.code).await;
        let mut answer = new.into_response();
        super::tell(&own, "signIn", &mut answer);
        answer
    };
    let done = api.changes.run(sign_in).await;
    done.map_err(|e| Refusal::Failed(Box::new(e)).into())
}

async fn new_session(
    api: &Api,
    headers: &HeaderMap,
    code: &str,
) -> Result<impl IntoResponse + use<>, Failure> {
    let new = api.operators.sign_in(code).await?;
    let New { value, of } = new.ok_or(Failure::Unauthorized)?;
    api.tries.forget();
    let life = (of.until - Utc::now()).num_seconds();
    let cookie = set_cookie(&value, life, headers);
    Ok((StatusCode::CREATED, cookie, session(&of)))
}

/// Only for a browser: a token has no session.
pub async fn get_session(
    Extension(caller): Extension<Caller>,
) -> Result<Json<BrowserSession>, Failure> {
    match caller {
        Caller::Session(of) => Ok(session(&of)),
        Caller::Token(_) => Err(Failure::Unauthorized),
    }
}

pub async fn sign_out(
    State(api): State<Arc<Api>>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, Failure> {
    let cookie = gate::cookie(&headers).filter(|_| matches!(caller, Caller::Session(_)));
    api.operators
        .sign_out(cookie.ok_or(Failure::Unauthorized)?)
        .await?;
    Ok((StatusCode::NO_CONTENT, set_cookie("", 0, &headers)))
}

fn shown(token: Token) -> RuntimeOperatorToken {
    RuntimeOperatorToken {
        id: token.id,
        name: token.name,
        created_at: time(token.created_at),
        expires_at: token.until.map(time),
        last_used_at: token.last_used_at.map(time),
    }
}

pub async fn list_tokens(
    State(api): State<Arc<Api>>,
    page: Page,
) -> Result<Json<RuntimeOperatorTokenList>, Failure> {
    let found = api
        .operators
        .tokens(page.after.as_deref(), page.look_up())
        .await?;
    let (tokens, next_cursor) = page.cut(found, |token| &token.id);
    Ok(Json(RuntimeOperatorTokenList {
        items: tokens.into_iter().map(shown).collect(),
        next_cursor,
    }))
}

/// Only a browser makes one. A script could make a token that outlives its own,
/// also after someone revoked it.
pub async fn create_token(
    State(api): State<Arc<Api>>,
    Extension(caller): Extension<Caller>,
    body: Body<RuntimeCreateOperatorToken>,
) -> Result<(StatusCode, Json<RuntimeNewOperatorToken>), Failure> {
    if let Caller::Token(_) = caller {
        let message = "a token cannot make tokens: sign in to make one";
        return Err(Failure::Forbidden(message.into()));
    }
    let until = body.value.expires_at.map(|at| at.parse::<DateTime<Utc>>());
    let until = until
        .transpose()
        .ok()
        .filter(|u| u.is_none_or(|u| u > Utc::now()));
    let until =
        until.ok_or_else(|| invalid("expiresAt is not in the future", "minimum@/expiresAt"))?;
    let New { value, of } = api.operators.create_token(&body.value.name, until).await?;
    let token = shown(of);
    Ok((
        StatusCode::CREATED,
        Json(RuntimeNewOperatorToken { token, value }),
    ))
}

pub async fn revoke_token(State(api): State<Arc<Api>>, Id(id): Id) -> Result<StatusCode, Failure> {
    if api.operators.revoke(&id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Refusal::NotFound.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tries_are_free_again_after_the_window() {
        let tries = Tries::default();
        let start = Instant::now();
        for _ in 0..TRIES {
            tries.begin(start).unwrap();
        }
        let last = start + WINDOW - Duration::from_millis(1);
        assert!(matches!(tries.begin(last), Err(Failure::RateLimited)));
        tries.begin(start + WINDOW).unwrap();
    }
}
