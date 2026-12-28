//! HTTP for every part of the daemon that calls a server itself: Jira,
//! Wanaku and the test of an MCP server.
//!
//! [`HttpClient`] is what they ask, so that a test can answer without a
//! server; [`Curl`] is the one client. The whole request goes to curl's
//! stdin, so no token, header or URL shows up in the process list.

use crate::process::{self, Exit, Spec, Unreachable, says_no_connection};
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use std::{fmt, time::Duration};

/// One request. Its `Debug` leaves out everything that may hold a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// A user name and password, sent as Basic auth.
    pub basic: Option<(String, String)>,
    pub body: Option<String>,
    /// How long the whole call may take.
    pub timeout: Duration,
    /// How long connecting may take, when that is less than `timeout`.
    pub connect_timeout: Option<Duration>,
    /// The most bytes the body of the answer may have; a longer one is an error.
    pub max_body: Option<u64>,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

impl Request {
    pub fn new(method: &'static str, url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            basic: None,
            body: None,
            timeout,
            connect_timeout: None,
            max_body: None,
        }
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Send `body` as JSON.
    #[must_use]
    pub fn json(mut self, body: &impl ToString) -> Self {
        self.body = Some(body.to_string());
        self.header("Content-Type", "application/json")
    }
}

/// What the server answered, whatever the status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    /// The value of the header `name`, in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The answer whose headers curl dumped as `head`. An interim answer, such
    /// as `100 Continue`, comes first with a status line of its own, so the
    /// last one counts. Trailers come after it, as more headers.
    fn new(head: &str, body: String) -> Result<Self> {
        let mut status = None;
        let mut headers = Vec::new();
        for line in head.lines() {
            if line.starts_with("HTTP/") {
                status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok());
                headers.clear();
            } else if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim().to_owned(), value.trim().to_owned()));
            }
        }
        let status =
            status.with_context(|| format!("no HTTP status in {:?}", process::tail(head, 200)))?;
        Ok(Self {
            status,
            headers,
            body,
        })
    }
}

/// Sends HTTP requests. An error means that no answer came, an
/// [`Unreachable`] one that there was no connection; a status such as 404 is
/// an answer.
#[async_trait]
pub trait HttpClient: Send + Sync + fmt::Debug {
    async fn send(&self, request: &Request) -> Result<Response>;
}

/// HTTP through the `curl` command.
#[derive(Clone, Copy, Debug, Default)]
pub struct Curl;

/// A double-quoted value of a curl config file.
fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The curl config for one request.
fn config(request: &Request) -> String {
    let mut lines = vec![
        format!("url = {}", quoted(&request.url)),
        format!("request = {}", quoted(request.method)),
        "silent".to_owned(),
        "show-error".to_owned(),
        // Apart from the body, which trailers would otherwise end up in.
        "dump-header = \"/dev/stderr\"".to_owned(),
        // A proxy's answer to CONNECT is not the server's.
        "suppress-connect-headers".to_owned(),
        // Whatever the user's own curl configuration says.
        "no-location".to_owned(),
    ];
    if let Some(connect) = request.connect_timeout {
        lines.push(format!("connect-timeout = {}", connect.as_secs_f64()));
    }
    if let Some(max) = request.max_body {
        lines.push(format!("max-filesize = {max}"));
    }
    for (name, value) in &request.headers {
        lines.push(format!("header = {}", quoted(&format!("{name}: {value}"))));
    }
    if let Some((user, password)) = &request.basic {
        lines.push(format!("user = {}", quoted(&format!("{user}:{password}"))));
    }
    if let Some(body) = &request.body {
        lines.push(format!("data-raw = {}", quoted(body)));
    }
    lines.join("\n") + "\n"
}

/// Why curl got no answer: what it says after any header it already dumped,
/// which may hold a secret, or how it ended when it said nothing.
fn failure(output: &process::Output) -> String {
    let said: Vec<_> = output
        .stderr
        .lines()
        .skip_while(|line| !line.starts_with("curl: "))
        .collect();
    if said.is_empty() {
        format!("curl failed: {:?}", output.exit)
    } else {
        said.join("\n").trim_end().to_owned()
    }
}

fn spec(request: &Request) -> Spec {
    Spec {
        program: "curl".into(),
        args: ["--config", "-"].map(str::to_owned).to_vec(),
        cwd: std::env::temp_dir(),
        stdin: Some(config(request)),
        timeout: request.timeout,
        ..Spec::default()
    }
}

#[async_trait]
impl HttpClient for Curl {
    async fn send(&self, request: &Request) -> Result<Response> {
        let spec = spec(request);
        let mut body = String::new();
        // An older curl does not stop at `max-filesize` when the server does not
        // say the size first.
        let max = request
            .max_body
            .and_then(|m| usize::try_from(m).ok())
            .unwrap_or(usize::MAX);
        let output = process::run(&spec, None, &mut |line| {
            if body.len() <= max {
                body.push_str(line);
                body.push('\n');
            }
        })
        .await?;
        if output.exit == Exit::TimedOut {
            // Not told apart from one slow request, as `gh` is: the scheduler
            // only asks GitHub whether it is there, not this server.
            let limit = request.timeout.as_secs();
            return Err(Unreachable(format!("no answer within {limit}s")).into());
        }
        if !output.success() {
            let why = failure(&output);
            if says_no_connection(&why) {
                return Err(Unreachable(why).into());
            }
            bail!("{why}");
        }
        Response::new(&output.stderr, body)
    }
}

/// `text` as one URL path segment or query value.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
