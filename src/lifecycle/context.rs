//! Pre-fetched issue and PR context written to `.amaru/context/` in the
//! worktree so the agent has the full picture from its first turn, without
//! tool calls to fetch it. Everything in it is third-party text, so it goes
//! through the prompt guard before it is written.

use super::Job;
use crate::{
    forge::{Feedback, FeedbackKind, Issue, IssueComment, PullRequest},
    settings::GuardInput,
};
use anyhow::{Context, Result};
use serde_json::json;
use std::path::{Path, PathBuf};

use super::profile::CONTEXT_DIR;

/// An issue the ticket's issue mentions, with its comments.
struct Referenced {
    number: u64,
    issue: Issue,
    comments: Vec<IssueComment>,
}

impl Job<'_> {
    /// Get the issue ready for an agent turn: fetch it with what it links
    /// to, screen the text with the guard, and write what passes to
    /// `.amaru/context/`, listing the files in `self.context_files`. Every
    /// turn that works on the issue goes through here, in the classic
    /// lifecycle and in workflow agent steps. A rejected issue stops the
    /// ticket, as on every other path; a rejected comment or referenced
    /// issue is left out, so that a third party cannot stop the work with a
    /// comment. For Jira, whose body carries the comments, the ticket's body
    /// is refreshed too.
    pub(super) async fn prepare_agent_input(&mut self) -> Result<()> {
        let worktree = self.worktree()?;
        let (repo, number) = (self.ticket.repo.clone(), self.ticket.number);
        let issue = self.svc.source.issue(&repo, number).await?;
        if self.ticket.key.is_some() {
            self.ticket.body.clone_from(&issue.body);
        }
        Box::pin(self.screen_issue(&issue)).await?;
        let comments = self.svc.source.all_comments(&repo, number).await?;
        let comments = Box::pin(self.keep_passed_comments("the issue", comments)).await?;
        let refs = find_references(&issue.body, &comments, issue.number);
        let referenced = Box::pin(self.referenced(&repo, &refs)).await?;
        let pr = self.context_pr(&repo).await?;
        let dir = ensure_dir(&worktree)?;
        self.context_files.clear();
        write_issue(&dir, &issue)?;
        self.context_files.push("issue.md".into());
        write_comments(&dir, &comments)?;
        if !comments.is_empty() {
            self.context_files.push("issue-comments.md".into());
        }
        self.write_referenced(&dir, &referenced)?;
        if let Some(pr) = pr {
            write_pr(&dir, &pr)?;
            self.context_files.push("pr.md".into());
        }
        Ok(())
    }

    fn write_referenced(&mut self, dir: &Path, referenced: &[Referenced]) -> Result<()> {
        // An issue left out this time must not stay from an earlier turn.
        remove_referenced(dir)?;
        for r in referenced {
            write_referenced_issue(dir, r.number, &r.issue, &r.comments)?;
            self.context_files
                .push(format!("referenced-issues/{}.md", r.number));
        }
        Ok(())
    }

    async fn keep_passed_comments(
        &self,
        on: &str,
        comments: Vec<IssueComment>,
    ) -> Result<Vec<IssueComment>> {
        let what = |c: &IssueComment| format!("comment {} by {} on {on}", c.id, c.author);
        self.keep_passed(GuardInput::Issue, comments, what, |c| c.body.as_str())
            .await
    }

    /// The issues mentioned as `#N`, each with its comments, that the guard
    /// lets through. One that cannot be fetched is left out.
    async fn referenced(&self, repo: &str, refs: &[u64]) -> Result<Vec<Referenced>> {
        let mut found = Vec::with_capacity(refs.len());
        for &number in refs {
            if let Some(r) = Box::pin(self.one_referenced(repo, number)).await? {
                found.push(r);
            }
        }
        Ok(found)
    }

    async fn one_referenced(&self, repo: &str, number: u64) -> Result<Option<Referenced>> {
        let what = format!("referenced issue #{number}");
        let issue = match self.svc.source.issue(repo, number).await {
            Ok(issue) => issue,
            Err(e) => {
                self.skip_context(&what, &e)?;
                return Ok(None);
            }
        };
        let text = format!("{}\n\n{}", issue.title, issue.body);
        if Box::pin(self.screen(GuardInput::Issue, &what, &text))
            .await?
            .is_some()
        {
            return Ok(None);
        }
        let comments = match self.svc.source.all_comments(repo, number).await {
            Ok(comments) => comments,
            Err(e) => {
                self.skip_context(&format!("the comments of {what}"), &e)?;
                Vec::new()
            }
        };
        let comments = Box::pin(self.keep_passed_comments(&what, comments)).await?;
        Ok(Some(Referenced {
            number,
            issue,
            comments,
        }))
    }

    /// The ticket's pull request, when it has one that can be fetched.
    async fn context_pr(&self, repo: &str) -> Result<Option<PullRequest>> {
        let Some(number) = self.ticket.pr_number else {
            return Ok(None);
        };
        match self.svc.forge.pr(repo, number).await {
            Ok(pr) => Ok(Some(pr)),
            Err(e) => {
                self.skip_context(&format!("pull request #{number}"), &e)?;
                Ok(None)
            }
        }
    }

    /// Record that optional context was left out: the turn goes on without
    /// it, and the agent can still fetch it itself.
    pub(super) fn skip_context(&self, what: &str, e: &anyhow::Error) -> Result<()> {
        let error = format!("{e:#}");
        self.log(&format!("left {what} out of the agent's context: {error}"));
        self.event("CONTEXT_SKIPPED", &json!({ "what": what, "error": error }))
    }
}

/// Remove the referenced issues an earlier turn wrote.
fn remove_referenced(dir: &Path) -> Result<()> {
    let sub = dir.join("referenced-issues");
    match std::fs::remove_dir_all(&sub) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("cannot remove {}", sub.display())),
    }
}

/// Prepare the context directory and return its path.
pub fn ensure_dir(worktree: &Path) -> Result<PathBuf> {
    let dir = worktree.join(CONTEXT_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let gitignore = dir.join(".gitignore");
    if !gitignore.exists() {
        std::fs::write(&gitignore, "*\n")?;
    }
    Ok(dir)
}

/// Format the manifest of written files for the prompt.
pub fn manifest(files: &[String]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let mut out =
        String::from("`.amaru/context/` contains the pre-fetched issue context for this work:\n");
    for f in files {
        let desc = match f.as_str() {
            "issue.md" => "issue title, body, labels, assignees",
            "issue-comments.md" => "all issue comments",
            "pr.md" => "pull request metadata",
            "pr-reviews.md" => "review comments to address",
            "pr-diff.md" => "current diff",
            other if other.starts_with("referenced-issues/") => "referenced issue",
            _ => "",
        };
        if desc.is_empty() {
            out.push_str(&format!("- {f}\n"));
        } else {
            out.push_str(&format!("- {f} — {desc}\n"));
        }
    }
    out.push_str("Read these files instead of fetching context with `gh` or other tools.");
    out
}

pub fn write_issue(dir: &Path, issue: &Issue) -> Result<()> {
    let state = if issue.open { "open" } else { "closed" };
    let labels = if issue.labels.is_empty() {
        String::new()
    } else {
        format!("\n**Labels:** {}", issue.labels.join(", "))
    };
    let assignees = if issue.assignees.is_empty() {
        String::new()
    } else {
        format!("\n**Assignees:** {}", issue.assignees.join(", "))
    };
    let content = format!(
        "# {} (#{}, {}){}{}\n\n{}\n",
        issue.title,
        issue.number,
        state,
        labels,
        assignees,
        issue.body.trim()
    );
    std::fs::write(dir.join("issue.md"), content).context("cannot write issue.md")
}

pub fn write_comments(dir: &Path, comments: &[IssueComment]) -> Result<()> {
    if comments.is_empty() {
        let _ = std::fs::remove_file(dir.join("issue-comments.md"));
        return Ok(());
    }
    let mut content = String::from("# Issue comments\n\n");
    for c in comments {
        content.push_str(&format!(
            "## {} ({})\n\n{}\n\n",
            c.author,
            c.created_at,
            c.body.trim()
        ));
    }
    std::fs::write(dir.join("issue-comments.md"), content).context("cannot write issue-comments.md")
}

pub fn write_referenced_issue(
    dir: &Path,
    number: u64,
    issue: &Issue,
    comments: &[IssueComment],
) -> Result<()> {
    let subdir = dir.join("referenced-issues");
    std::fs::create_dir_all(&subdir)?;
    let state = if issue.open { "open" } else { "closed" };
    let mut content = format!(
        "# {} (#{}, {})\n\n{}\n",
        issue.title,
        number,
        state,
        issue.body.trim()
    );
    if !comments.is_empty() {
        content.push_str("\n## Comments\n\n");
        for c in comments {
            content.push_str(&format!(
                "### {} ({})\n\n{}\n\n",
                c.author,
                c.created_at,
                c.body.trim()
            ));
        }
    }
    std::fs::write(subdir.join(format!("{number}.md")), content)
        .with_context(|| format!("cannot write referenced-issues/{number}.md"))
}

pub fn write_pr(dir: &Path, pr: &PullRequest) -> Result<()> {
    let state = if pr.merged {
        "merged"
    } else if pr.open {
        "open"
    } else {
        "closed"
    };
    let sha = &pr.head_sha[..pr.head_sha.len().min(10)];
    let content = format!(
        "# Pull request #{} ({})\n\n\
         **URL:** {}\n\
         **Head:** {} ({})\n\
         **Mergeable:** {}\n",
        pr.number,
        state,
        pr.url,
        pr.head_ref,
        sha,
        pr.mergeable.map_or("unknown".into(), |m| m.to_string())
    );
    std::fs::write(dir.join("pr.md"), content).context("cannot write pr.md")
}

pub fn write_pr_reviews(dir: &Path, feedback: &[Feedback]) -> Result<()> {
    let reviews: Vec<&Feedback> = feedback
        .iter()
        .filter(|f| !matches!(f.kind, FeedbackKind::FailedCheck))
        .collect();
    if reviews.is_empty() {
        let _ = std::fs::remove_file(dir.join("pr-reviews.md"));
        return Ok(());
    }
    let mut content = String::from("# Pull request reviews and comments\n\n");
    for f in reviews {
        let place = match (&f.path, f.line) {
            (Some(path), Some(line)) => format!(" on `{path}:{line}`"),
            (Some(path), None) => format!(" on `{path}`"),
            _ => String::new(),
        };
        content.push_str(&format!(
            "## {:?} by {}{}\n\n{}\n\n",
            f.kind,
            f.author,
            place,
            f.body.trim()
        ));
    }
    std::fs::write(dir.join("pr-reviews.md"), content).context("cannot write pr-reviews.md")
}

const MAX_DIFF_BYTES: usize = 50_000;

pub fn write_pr_diff(dir: &Path, diff: &str) -> Result<()> {
    if diff.trim().is_empty() {
        let _ = std::fs::remove_file(dir.join("pr-diff.md"));
        return Ok(());
    }
    let body = if diff.len() > MAX_DIFF_BYTES {
        let end = (0..=MAX_DIFF_BYTES)
            .rev()
            .find(|i| diff.is_char_boundary(*i))
            .unwrap_or(0);
        format!(
            "{}...\n\n(truncated, {} bytes total)\n",
            &diff[..end],
            diff.len()
        )
    } else {
        diff.to_owned()
    };
    let content = format!("# Pull request diff\n\n```diff\n{body}```\n");
    std::fs::write(dir.join("pr-diff.md"), content).context("cannot write pr-diff.md")
}

const MAX_REFERENCED_ISSUES: usize = 10;

/// Issue numbers referenced as `#NNN` in the body and comments.
pub fn find_references(body: &str, comments: &[IssueComment], own: u64) -> Vec<u64> {
    let mut found = Vec::new();
    extract_refs(body, own, &mut found);
    for c in comments {
        extract_refs(&c.body, own, &mut found);
    }
    found.truncate(MAX_REFERENCED_ISSUES);
    found
}

fn extract_refs(text: &str, own: u64, found: &mut Vec<u64>) {
    for (pos, _) in text.match_indices('#') {
        if pos > 0 && text.as_bytes()[pos - 1].is_ascii_alphanumeric() {
            continue;
        }
        let after = &text[pos + 1..];
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u64>()
            && n != own
            && n > 0
            && !found.contains(&n)
        {
            found.push(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_issue_references() {
        let comments = [IssueComment {
            body: "see #3 and #4".into(),
            ..IssueComment::default()
        }];
        let refs = find_references("Depends on #1, see #2", &comments, 5);
        assert_eq!(refs, [1, 2, 3, 4]);
    }

    #[test]
    fn skips_own_number_and_non_references() {
        let refs = find_references("fix #5, not a&# or word#7", &[], 5);
        assert!(refs.is_empty());
    }

    #[test]
    fn caps_at_max() {
        let body = (1..=20)
            .map(|n| format!("#{n}"))
            .collect::<Vec<_>>()
            .join(" ");
        let refs = find_references(&body, &[], 0);
        assert_eq!(refs.len(), MAX_REFERENCED_ISSUES);
    }

    #[test]
    fn writes_issue_file() {
        let dir = tempfile::tempdir().unwrap();
        let issue = Issue {
            number: 42,
            title: "Fix the parser".into(),
            body: "It crashes on empty input".into(),
            labels: vec!["bug".into()],
            assignees: vec!["alice".into()],
            open: true,
            ..Issue::default()
        };
        write_issue(dir.path(), &issue).unwrap();
        let content = std::fs::read_to_string(dir.path().join("issue.md")).unwrap();
        assert!(content.contains("Fix the parser (#42, open)"));
        assert!(content.contains("**Labels:** bug"));
        assert!(content.contains("**Assignees:** alice"));
        assert!(content.contains("It crashes on empty input"));
    }

    #[test]
    fn writes_comments_file() {
        let dir = tempfile::tempdir().unwrap();
        let comments = vec![IssueComment {
            author: "bob".into(),
            body: "I can reproduce this".into(),
            created_at: "2024-01-01T00:00:00Z".into(),
            ..IssueComment::default()
        }];
        write_comments(dir.path(), &comments).unwrap();
        let content = std::fs::read_to_string(dir.path().join("issue-comments.md")).unwrap();
        assert!(content.contains("bob"));
        assert!(content.contains("I can reproduce this"));
    }

    #[test]
    fn writes_no_comments_file_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        write_comments(dir.path(), &[]).unwrap();
        assert!(!dir.path().join("issue-comments.md").exists());
    }

    #[test]
    fn manifest_lists_written_files_with_descriptions() {
        let files = vec![
            "issue.md".into(),
            "issue-comments.md".into(),
            "referenced-issues/42.md".into(),
            "pr.md".into(),
        ];
        let m = manifest(&files);
        assert!(m.contains("- issue.md — issue title"));
        assert!(m.contains("- issue-comments.md — all issue comments"));
        assert!(m.contains("- referenced-issues/42.md — referenced issue"));
        assert!(m.contains("- pr.md — pull request metadata"));
        assert!(m.contains("Read these files instead of fetching"));
    }

    #[test]
    fn manifest_is_empty_when_no_files() {
        assert!(manifest(&[]).is_empty());
    }

    #[test]
    fn truncates_large_diffs() {
        let dir = tempfile::tempdir().unwrap();
        let big = "x".repeat(MAX_DIFF_BYTES + 1000);
        write_pr_diff(dir.path(), &big).unwrap();
        let content = std::fs::read_to_string(dir.path().join("pr-diff.md")).unwrap();
        assert!(content.contains("truncated"));
        assert!(content.len() < MAX_DIFF_BYTES + 500);
    }
}
