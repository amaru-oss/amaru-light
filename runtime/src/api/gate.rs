//! What a request has to prove before its operation sees it (ADR-0138 in
//! amaru-oss/amaru-docs).

use super::{Api, Failure};
use crate::domain::{Caller, Record, Refusal};
use axum::{
    extract::{Request, State},
    http::{HeaderMap, Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{net::IpAddr, sync::Arc};

pub const COOKIE: &str = "amaru_runtime_session";
const CSRF: &str = "X-Amaru-CSRF";

/// Let through only what was sent to this Runtime, and by none but its own
/// pages. This is for each request, also those that open a WebSocket.
pub async fn place(
    State(api): State<Arc<Api>>,
    request: Request,
    next: Next,
) -> Result<Response, Failure> {
    let host = text(request.headers(), header::HOST.as_str());
    let host = host
        .filter(|host| is_known(host, &api.names))
        .ok_or_else(|| {
            let message =
                "the Host header is not localhost, an IP address or one of the setting `names`";
            Failure::ForbiddenOrigin(message.into())
        })?;
    // A page at `http://name` counts as one at `https://name`. That matters for a
    // WebSocket, which has neither the CSRF token nor a hidden answer: settle it
    // before the first one is served.
    if let Some(origin) = request.headers().get(header::ORIGIN) {
        // Not the scheme: a proxy can add HTTPS.
        let origin = origin.to_str().ok().and_then(|o| o.split_once("://"));
        if !origin.is_some_and(|(_, from)| from.eq_ignore_ascii_case(host)) {
            let message = "a page of another origin sent this request";
            return Err(Failure::ForbiddenOrigin(message.into()));
        }
    }
    Ok(next.run(request).await)
}

/// A page can point a name of its own at this machine, but no IP address.
fn is_known(host: &str, names: &[String]) -> bool {
    if let Some(rest) = host.strip_prefix('[') {
        let address = rest.split_once(']').map(|(address, _)| address);
        return address.is_some_and(|a| a.parse::<IpAddr>().is_ok());
    }
    let name = host.split_once(':').map_or(host, |(name, _)| name);
    name.eq_ignore_ascii_case("localhost")
        || name.parse::<IpAddr>().is_ok()
        || names.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// Find out who asks, do the operation with this id, and record a change.
pub async fn guard(
    State((api, operation)): State<(Arc<Api>, &'static str)>,
    mut request: Request,
    next: Next,
) -> Result<Response, Failure> {
    let caller = authenticate(&api, request.method(), request.headers()).await?;
    let name = caller.name();
    let path = request.uri().path().to_owned();
    let reads = is_read(request.method());
    request.extensions_mut().insert(caller);
    if reads {
        return Ok(next.run(request).await);
    }
    // Recorded and reported in the same task, as the caller can be gone by then.
    let changes = api.changes.clone();
    let done = changes.run(async move {
        let mut answer = next.run(request).await;
        super::tell(&api, operation, &mut answer);
        let status = answer.status().as_u16();
        let record = Record {
            caller: name,
            operation,
            path,
            status,
        };
        keep(&api, record).await;
        answer
    });
    done.await.map_err(|e| Refusal::Failed(Box::new(e)).into())
}

/// Record a change. It is done already, so a failure is only reported.
pub async fn keep(api: &Api, record: Record) {
    let operation = record.operation;
    if let Err(refusal) = api.operators.record(record).await {
        (api.report)(operation, &format!("this was not recorded: {refusal:?}"));
    }
}

const fn is_read(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD)
}

async fn authenticate(api: &Api, method: &Method, headers: &HeaderMap) -> Result<Caller, Failure> {
    let given = text(headers, header::AUTHORIZATION.as_str()).and_then(|v| v.split_once(' '));
    // Another scheme is for a proxy that passes its header on.
    if let Some((_, value)) = given.filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")) {
        let token = api.operators.token(value.trim()).await?;
        return token.map(Caller::Token).ok_or(Failure::Unauthorized);
    }
    let cookie = cookie(headers).ok_or(Failure::Unauthorized)?;
    let session = api.operators.session(cookie).await?;
    let session = session.ok_or(Failure::Unauthorized)?;
    if !is_read(method) && text(headers, CSRF) != Some(&session.csrf) {
        return Err(Failure::Forbidden(format!(
            "{CSRF} is not the csrfToken of the session"
        )));
    }
    Ok(Caller::Session(session))
}

/// The value of the session cookie.
pub fn cookie(headers: &HeaderMap) -> Option<&str> {
    let all = headers.get_all(header::COOKIE).iter();
    let mut pairs = all
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'));
    pairs.find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == COOKIE).then_some(value)
    })
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// The answer to a path without an operation: a stranger learns nothing.
pub async fn nothing(State(api): State<Arc<Api>>, request: Request) -> Response {
    if let Err(refused) = authenticate(&api, request.method(), request.headers()).await {
        let mut answer = refused.into_response();
        super::tell(&api, "authenticate", &mut answer);
        return answer;
    }
    let (method, path) = (request.method(), request.uri().path());
    Failure::NotFound(format!("this Amaru Runtime does not serve {method} {path}")).into_response()
}
