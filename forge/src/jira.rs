//! Jira issues as a ticket source, through its REST API (version 2, which
//! Jira Server and Data Center, such as the ASF's, serve).
//!
//! A Jira project is tied to one GitHub repository in the project file. The
//! ticket keeps that repository and the number of the Jira key, so
//! `CAMEL-12345` becomes ticket number 12345 of `apache/camel`. Pull requests
//! and reviews stay on GitHub.
//!
//! Reading public issues needs no account. Comments need a personal access
//! token and are best-effort, as labels are on GitHub: an issue tracker the
//! bot may not write to must not stop the work. Jira issues are never
//! labelled.

use super::{Issue, IssueComment, OpenedIssue, Selector, TicketSource, notice::begins_like_one};
use amaru_support::{
    http::{HttpClient, Request, encode},
    process,
};
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::{fmt, sync::Arc, time::Duration};
use tokio::sync::OnceCell;

mod settings;
mod wiki;
pub use settings::JiraSettings;
use wiki::from_wiki;

/// The fields the daemon reads from an issue.
const FIELDS: &str =
    "summary,description,labels,reporter,assignee,fixVersions,created,status,issuelinks";

/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(90);

/// How requests sign in.
#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    Anonymous,
    /// A personal access token sent as a bearer token.
    Bearer(String),
    /// A user name with the token as its password.
    Basic {
        user: String,
        token: String,
    },
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print the token.
        f.write_str(match self {
            Self::Anonymous => "Anonymous",
            Self::Bearer(_) => "Bearer",
            Self::Basic { .. } => "Basic",
        })
    }
}

/// A JQL string literal.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn is_open(fields: &Value) -> bool {
    fields["status"]["statusCategory"]["key"] != "done"
}

/// Turn the daemon's Markdown comments into Jira wiki markup: headings,
/// inline code and quoted lines. Code fences and what they hold are left
/// as they are; `from_wiki` keeps them too, so the comment reads back as
/// it was written.
pub fn to_wiki(markdown: &str) -> String {
    let mut out = Vec::new();
    let mut quoting = false;
    let mut fence: Option<&str> = None;
    for line in markdown.lines() {
        if let Some(open) = fence {
            fence = (!wiki::closes_fence(line, open)).then_some(open);
            out.push(line.to_owned());
            continue;
        }
        let quote = line
            .strip_prefix("> ")
            .or_else(|| (line == ">").then_some(""));
        if quote.is_some() != quoting {
            out.push("{quote}".to_owned());
            quoting = !quoting;
        }
        fence = wiki::fence_of(line).filter(|_| quote.is_none());
        let line = quote.unwrap_or(line);
        out.push(if fence.is_some() {
            line.to_owned()
        } else {
            wiki_line(line)
        });
    }
    if quoting {
        out.push("{quote}".to_owned());
    }
    out.join("\n")
}

/// One line of Markdown outside code: `## Title` becomes `h2. Title`.
fn wiki_line(line: &str) -> String {
    let level = line.len() - line.trim_start_matches('#').len();
    match line[level..].strip_prefix(' ') {
        Some(title) if (1..=6).contains(&level) => format!("h{level}. {}", inline_code(title)),
        _ => inline_code(line),
    }
}

fn inline_code(line: &str) -> String {
    let parts: Vec<&str> = line.split('`').collect();
    if parts.len().is_multiple_of(2) {
        // An unmatched backtick: leave the line alone.
        return line.to_owned();
    }
    parts
        .iter()
        .enumerate()
        .map(|(i, part)| {
            if i % 2 == 1 {
                format!("{{{{{part}}}}}")
            } else {
                (*part).to_owned()
            }
        })
        .collect()
}

/// The issues of one Jira project.
#[derive(Clone, Debug)]
pub struct Jira {
    settings: JiraSettings,
    auth: Auth,
    http: Arc<dyn HttpClient>,
    /// The account the token belongs to, once Jira told.
    account: OnceCell<Option<String>>,
}

impl Jira {
    /// A source that signs in with the token from the environment, if any.
    pub fn new(settings: JiraSettings, http: Arc<dyn HttpClient>) -> Self {
        let auth = match (settings.token(), &settings.user) {
            (None, _) => Auth::Anonymous,
            (Some(token), None) => Auth::Bearer(token),
            (Some(token), Some(user)) => Auth::Basic {
                user: user.clone(),
                token,
            },
        };
        Self::with_auth(settings, http, auth)
    }

    pub const fn with_auth(settings: JiraSettings, http: Arc<dyn HttpClient>, auth: Auth) -> Self {
        Self {
            settings,
            auth,
            http,
            account: OnceCell::const_new(),
        }
    }

    /// Send one request, signed in, and read the JSON it answers.
    async fn send(&self, request: Request) -> Result<Value> {
        let mut request = request.header("Accept", "application/json");
        match &self.auth {
            Auth::Anonymous => {}
            Auth::Bearer(token) => {
                request = request.header("Authorization", &format!("Bearer {token}"));
            }
            Auth::Basic { user, token } => request.basic = Some((user.clone(), token.clone())),
        }
        let url = &request.url;
        let answer = self
            .http
            .send(&request)
            .await
            .with_context(|| url.clone())?;
        let body = answer.body.trim();
        if answer.status >= 400 {
            bail!(
                "{url}: the server answered {} {}",
                answer.status,
                process::tail(body, 500)
            );
        }
        if body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(body).with_context(|| format!("{url} returned invalid JSON"))
    }

    async fn get(&self, url: &str) -> Result<Value> {
        self.send(Request::new("GET", url, TIMEOUT)).await
    }

    async fn post(&self, url: &str, body: &Value) -> Result<Value> {
        self.send(Request::new("POST", url, TIMEOUT).json(body))
            .await
    }

    fn api(&self, path: &str) -> String {
        format!(
            "{}/rest/api/2/{path}",
            self.settings.url.trim_end_matches('/')
        )
    }

    /// The number of a key of this project.
    fn number(&self, key: &str) -> Option<u64> {
        let (project, number) = key.rsplit_once('-')?;
        project
            .eq_ignore_ascii_case(&self.settings.project)
            .then(|| number.parse().ok())
            .flatten()
    }

    /// Open issues of this project the issue is blocked by or depends on.
    fn blockers(&self, fields: &Value) -> Vec<u64> {
        let mut found = Vec::new();
        for link in items(&fields["issuelinks"]) {
            let kind = &link["type"];
            let inward = text(&kind["inward"]).to_lowercase();
            let outward = text(&kind["outward"]).to_lowercase();
            let other = if link["inwardIssue"].is_object() && inward.contains("blocked by") {
                &link["inwardIssue"]
            } else if link["outwardIssue"].is_object() && outward.starts_with("depends") {
                &link["outwardIssue"]
            } else {
                continue;
            };
            if let Some(n) = self.number(&text(&other["key"]))
                && is_open(&other["fields"])
                && !found.contains(&n)
            {
                found.push(n);
            }
        }
        found
    }

    fn to_issue(&self, raw: &Value) -> Result<Issue> {
        let key = text(&raw["key"]);
        let number = self
            .number(&key)
            .with_context(|| format!("'{key}' is not an issue of {}", self.settings.project))?;
        let fields = &raw["fields"];
        let version = items(&fields["fixVersions"]).first();
        Ok(Issue {
            number,
            key: Some(key.clone()),
            title: text(&fields["summary"]),
            body: from_wiki(&text(&fields["description"])),
            labels: items(&fields["labels"]).iter().map(text).collect(),
            assignees: user(&fields["assignee"]).into_iter().collect(),
            milestone: version.map(|v| text(&v["name"])),
            milestone_due: version.and_then(|v| v["releaseDate"].as_str().map(str::to_owned)),
            open: is_open(fields),
            created_at: text(&fields["created"]),
            author: user(&fields["reporter"]).unwrap_or_default(),
            blocked_by: self.blockers(fields),
        })
    }

    /// Open issues of this project matching `condition`, oldest first.
    async fn search(&self, condition: &str) -> Result<Vec<Issue>> {
        let jql = format!(
            "project = {} AND statusCategory != Done AND ({condition}) ORDER BY created ASC",
            literal(&self.settings.project)
        );
        let url = self.api(&format!(
            "search?jql={}&maxResults=100&fields={FIELDS}",
            encode(&jql)
        ));
        let found = self.get(&url).await?;
        items(&found["issues"])
            .iter()
            .map(|raw| self.to_issue(raw))
            .collect()
    }

    /// Reach the server, and sign in when a token is set; describes the result.
    async fn check(&self) -> Result<String> {
        if self.auth == Auth::Anonymous {
            let info = self.get(&self.api("serverInfo")).await?;
            return Ok(format!(
                "Jira {} without a token: reads only, no comments",
                text(&info["version"])
            ));
        }
        let me = self.get(&self.api("myself")).await?;
        let comments = if self.settings.comment {
            "comments on"
        } else {
            "comments off"
        };
        Ok(format!("signed in as {}, {comments}", text(&me["name"])))
    }

    fn can_comment(&self) -> bool {
        self.settings.comment && self.auth != Auth::Anonymous
    }
}

/// Who a user is on this server: the user name, or the account id on Jira
/// Cloud, which has no user names. Not the display name: anybody can choose
/// that freely. `None` for nobody, such as the author of an anonymous comment.
fn user(raw: &Value) -> Option<String> {
    let id = raw["name"].as_str().or_else(|| raw["accountId"].as_str());
    id.filter(|id| !id.is_empty()).map(str::to_owned)
}

fn to_comment(raw: &Value) -> IssueComment {
    IssueComment {
        id: text(&raw["id"]),
        author: user(&raw["author"]).unwrap_or_default(),
        body: from_wiki(text(&raw["body"]).trim()),
        created_at: text(&raw["created"]),
        author_is_bot: false,
    }
}

#[async_trait]
impl TicketSource for Jira {
    async fn eligible(&self, _: &str, selector: &Selector) -> Result<Vec<Issue>> {
        let mut clauses = Vec::new();
        if !selector.labels.is_empty() {
            let labels: Vec<String> = selector.labels.iter().map(|l| literal(l)).collect();
            clauses.push(format!("labels in ({})", labels.join(", ")));
        }
        if let Some(login) = &selector.assignee {
            clauses.push(format!("assignee = {}", literal(login)));
        }
        if let Some(jql) = &self.settings.jql {
            clauses.push(format!("({jql})"));
        }
        if clauses.is_empty() {
            // Claimed by hand only.
            return Ok(Vec::new());
        }
        self.search(&clauses.join(" OR ")).await
    }

    async fn milestone(&self, _: &str, milestone: &str) -> Result<Vec<Issue>> {
        self.search(&format!("fixVersion = {}", literal(milestone)))
            .await
    }

    async fn issue(&self, _: &str, number: u64) -> Result<Issue> {
        let key = self.settings.key(number);
        let url = self.api(&format!("issue/{key}?fields={FIELDS}"));
        let raw = self.get(&url).await?;
        self.to_issue(&raw)
    }

    /// The discussion in Markdown, which the prompts and the ticket page
    /// expect, rather than the wiki markup Jira gives. Amaru's own notices are
    /// left out here: only Jira knows under which name Amaru wrote them.
    async fn all_comments(&self, _: &str, number: u64) -> Result<Vec<IssueComment>> {
        let key = self.settings.key(number);
        let url = self.api(&format!("issue/{key}?fields=comment"));
        let raw = self.get(&url).await?;
        let all = items(&raw["fields"]["comment"]["comments"]).iter();
        Ok(all
            .map(to_comment)
            .filter(|c| !begins_like_one(&c.body))
            .collect())
    }

    async fn signed_in_as(&self, _: &str) -> Result<Option<String>> {
        if self.auth == Auth::Anonymous {
            return Ok(None);
        }
        let ask = async || {
            let me = self.get(&self.api("myself")).await?;
            anyhow::Ok(user(&me))
        };
        self.account.get_or_try_init(ask).await.cloned()
    }

    async fn comment(&self, _: &str, number: u64, body: &str) -> Result<()> {
        if !self.can_comment() {
            return Ok(());
        }
        let key = self.settings.key(number);
        let url = self.api(&format!("issue/{key}/comment"));
        let payload = json!({ "body": to_wiki(body) });
        if let Err(e) = self.post(&url, &payload).await {
            // The work goes on without the note on the issue.
            amaru_support::log(&format!("{key}: cannot comment: {e:#}"));
        }
        Ok(())
    }

    /// Open it as a task, with the token's account as its reporter.
    async fn create_issue(&self, _: &str, title: &str, body: &str) -> Result<OpenedIssue> {
        if self.auth == Auth::Anonymous {
            bail!(
                "opening a Jira issue needs a token in {}",
                self.settings.token_env
            );
        }
        let fields = json!({
            "project": { "key": self.settings.project },
            "issuetype": { "name": "Task" },
            "summary": title,
            "description": to_wiki(body),
        });
        let url = self.api("issue");
        let raw = self.post(&url, &json!({ "fields": fields })).await?;
        let key = text(&raw["key"]);
        anyhow::ensure!(!key.is_empty(), "{url}: Jira gave no key");
        Ok(OpenedIssue {
            url: self.settings.browse(&key),
            name: key,
        })
    }

    async fn add_label(&self, _: &str, number: u64, label: &str) -> Result<()> {
        bail!(
            "{} is a Jira issue; Amaru does not label those ({label})",
            self.settings.key(number)
        )
    }

    async fn remove_label(&self, _: &str, _: u64, _: &str) -> Result<()> {
        Ok(())
    }

    async fn check_access(&self, _: &str) -> Result<Option<String>> {
        let basic = matches!(self.auth, Auth::Basic { .. });
        match self.check().await {
            Err(e) if basic && refused(&format!("{e:#}")) => Err(with_hint(&e)),
            result => result.map(Some),
        }
    }
}

/// The error of a refused sign-in that was sent as Basic auth, with what to
/// do. Jira Server and Data Center, such as the ASF's, take a personal access
/// token only as a bearer token; Jira Cloud takes an API token only as a
/// Basic auth password, so the hint is a condition, not an order. The hint
/// goes on the first line, which is what the checks show.
fn with_hint(error: &anyhow::Error) -> anyhow::Error {
    let error = format!("{error:#}");
    let first = error.lines().next().unwrap_or_default().trim();
    anyhow::anyhow!(
        "{first} (if the token is a personal access token, remove the Jira user from the project's settings: \
         Jira Server and Data Center take it as a bearer token)"
    )
}

/// Whether a Jira error says the server refused the credentials.
fn refused(error: &str) -> bool {
    error.contains("AUTHENTICATION_DENIED")
        || ["401", "403"].iter().any(|code| {
            error.match_indices(code).any(|(at, _)| {
                let before = error[..at].chars().next_back();
                let after = error[at + code.len()..].chars().next();
                !before.is_some_and(|c| c.is_ascii_alphanumeric())
                    && !after.is_some_and(|c| c.is_ascii_alphanumeric())
            })
        })
}

#[cfg(test)]
mod tests;
