//! The requests of a plugin: which ones the daemon sends, and with what.
//!
//! A plugin names a host of its manifest and a path. The address is the one a
//! person approved, so the plugin cannot reach another server, and redirects
//! are not followed. A `${NAME}` in a header becomes the secret of that name,
//! if it is one for that host.

use super::{Approval, PluginVersion};
use crate::mcp::{expand, redact, references};
use amaru_plugin::protocol::{Fetch, Response};
use amaru_support::{
    http::{HttpClient, Request},
    process::TooLong,
};
use std::{collections::BTreeMap, time::Duration};

/// How many requests one run may send.
pub(super) const MAX_REQUESTS: usize = 50;
/// How many headers a request may have.
const MAX_HEADERS: usize = 50;
/// The largest body of a request or an answer.
const MAX_BODY: usize = 1024 * 1024;
/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Headers that say where a request goes or how long it is: the daemon's.
const RESERVED: &[&str] = &["host", "content-length", "transfer-encoding", "connection"];

/// A secret of the plugin, and the host it is for.
#[derive(Clone)]
struct Bound {
    host: String,
    /// None when it is optional and has no value.
    value: Option<String>,
}

/// What a plugin may send, and the client that sends it.
pub struct Gate<'a> {
    http: &'a dyn HttpClient,
    hosts: BTreeMap<String, String>,
    secrets: BTreeMap<String, Bound>,
    sent: usize,
}

impl std::fmt::Debug for Gate<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate").finish_non_exhaustive()
    }
}

/// The method as the client takes it.
fn method(name: &str) -> Result<&'static str, String> {
    ["GET", "POST", "PUT", "PATCH", "DELETE"]
        .into_iter()
        .find(|m| *m == name)
        .ok_or_else(|| format!("the method {name:?} is not GET, POST, PUT, PATCH or DELETE"))
}

/// Whether a request only reads, so that sending it twice does no harm.
pub fn only_reads(fetch: &Fetch) -> bool {
    fetch.method == "GET"
}

/// Whether `path` is a path and query as a URL has them, with nothing in it
/// that the client would read as something else (it expands `{a,b}` and `[1-9]`).
fn is_path(path: &str) -> bool {
    path.len() <= 8 * 1024
        && path.starts_with('/')
        && path
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"#\"<>\\^`{|}[]".contains(&b))
}

fn is_header_name(name: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    !name.is_empty()
        && name.bytes().all(allowed)
        && !RESERVED.iter().any(|r| r.eq_ignore_ascii_case(name))
}

impl<'a> Gate<'a> {
    /// The gate of a version, as `approval` opens it. `lookup` gives the value
    /// of one of Amaru's secrets.
    pub fn new(
        http: &'a dyn HttpClient,
        version: &PluginVersion,
        approval: &Approval,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        let bound = version.manifest.secrets.iter().map(|s| {
            let value = approval.secrets.get(&s.name).and_then(|n| lookup(n));
            let host = s.host.clone();
            (s.name.clone(), Bound { host, value })
        });
        Self {
            http,
            hosts: approval.hosts.clone(),
            secrets: bound.collect(),
            sent: 0,
        }
    }

    /// The request to send for `fetch`, or why the daemon does not send it.
    pub fn check(&mut self, fetch: &Fetch) -> Result<Request, String> {
        self.sent += 1;
        if self.sent > MAX_REQUESTS {
            return Err(format!("a step may send {MAX_REQUESTS} requests"));
        }
        let method = method(&fetch.method)?;
        let address = self
            .hosts
            .get(&fetch.host)
            .ok_or_else(|| format!("nobody approved an address for the host {:?}", fetch.host))?;
        if !is_path(&fetch.path) {
            return Err(format!("{:?} is not a path of a URL", fetch.path));
        }
        if fetch.body.as_ref().is_some_and(|b| b.len() > MAX_BODY) {
            return Err(format!("the body is larger than {} MB", MAX_BODY >> 20));
        }
        let mut request = Request::new(method, format!("{address}{}", fetch.path), TIMEOUT);
        request.headers = self.headers(fetch)?;
        request.body.clone_from(&fetch.body);
        request.max_body = Some(MAX_BODY as u64);
        Ok(request)
    }

    fn headers(&self, fetch: &Fetch) -> Result<Vec<(String, String)>, String> {
        if fetch.headers.len() > MAX_HEADERS {
            return Err(format!("a request may have {MAX_HEADERS} headers"));
        }
        let mut out = Vec::with_capacity(fetch.headers.len());
        for (name, value) in &fetch.headers {
            if !is_header_name(name) {
                return Err(format!("the header {name:?} is not allowed"));
            }
            let value = self.with_secrets(&fetch.host, value)?;
            if value.chars().any(char::is_control) {
                return Err(format!("the header {name} has a value of several lines"));
            }
            out.push((name.clone(), value));
        }
        Ok(out)
    }

    /// The value of a header for `host`, with the secrets it names.
    fn with_secrets(&self, host: &str, value: &str) -> Result<String, String> {
        for name in references(value).map_err(|e| format!("{e:#}"))? {
            match self.secrets.get(&name).filter(|b| b.host == host) {
                None => return Err(format!("the plugin has no secret {name} for {host}")),
                Some(b) if b.value.is_none() => {
                    return Err(format!("the secret {name} is not set"));
                }
                Some(_) => {}
            }
        }
        let lookup = |name: &str| self.secrets.get(name)?.value.clone();
        expand(value, &lookup).ok_or_else(|| "a secret is not set".to_owned())
    }

    /// Send a request that [`Self::check`] let through. The answer has no
    /// secret in it, even if the server repeats one.
    pub async fn send(&self, request: &Request) -> Result<Response, String> {
        let answer = self.http.send(request).await;
        let secrets: Vec<String> = self
            .secrets
            .values()
            .filter_map(|b| b.value.clone())
            .collect();
        let answer = answer.map_err(|e| {
            if e.is::<TooLong>() {
                return format!("the answer is larger than {} MB", MAX_BODY >> 20);
            }
            redact(&format!("{e:#}"), &secrets)
        })?;
        let header = |(name, value): &(String, String)| (name.clone(), redact(value, &secrets));
        Ok(Response {
            status: answer.status,
            headers: answer.headers.iter().map(header).collect(),
            body: redact(&answer.body, &secrets),
        })
    }
}

#[cfg(test)]
mod tests;
