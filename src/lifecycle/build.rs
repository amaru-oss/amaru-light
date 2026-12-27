//! The work on a failed build of a project's base branch: its second try, and
//! the issue that reports it.

use super::{
    Job, Services, blocked, end_retry, go_on, note_label_skipped,
    rerun::{self, Next, asked, next, refused, start_again},
    try_label,
};
use crate::{
    db::NewBuild,
    forge::{Build, BuildResult, FailedJob},
    process::tail,
    settings::ProjectSettings,
    ticket::{BuildData, State, Ticket},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde_json::json;

/// How many failed jobs a ticket and its issue show, and how much of each log.
/// GitHub takes 65,536 characters.
const JOBS: usize = 3;
const LOG_BYTES: usize = 6000;

/// What the agent is asked for, on top of the text about the build.
pub(super) const TASK: &str = "This is a build that failed, not an issue that somebody wrote: the text below has the end of the logs of its failed jobs. Find the cause and fix it; do not skip, disable or weaken what fails. When the cause is not in this repository, such as a registry that is down, a secret that is missing or a runner without the label that a job asks for, change nothing, report \"blocked\" and say what a person has to do.";

/// What the issue about a build asks for. Posted on GitHub: in the indicative, as
/// the prompt guard takes an instruction for an injection.
const WANTED: &str = "A fix changes the cause, and does not skip or weaken what fails. A cause that is not in this repository needs a person instead.";

/// The ticket for a failed build of `project`.
pub(crate) async fn describe(svc: &Services, project: &ProjectSettings, build: Build) -> NewBuild {
    let branch = &project.base_branch;
    NewBuild {
        repo: project.repo.clone(),
        run: build.id,
        title: format!("The {} workflow fails on {branch}", build.name),
        body: read(svc, project, &build).await,
        build: BuildData {
            workflow: build.workflow,
            name: build.name,
            commit: build.commit,
            url: build.url,
            issue: None,
            passed: false,
        },
    }
}

/// What is known of a failed build, with the logs of its failed jobs. Without
/// them when they cannot be read: the link still leads there.
async fn read(svc: &Services, project: &ProjectSettings, build: &Build) -> String {
    let repo = &project.repo;
    let jobs = svc.forge.failed_jobs(repo, build.id, JOBS).await;
    let jobs = jobs.unwrap_or_else(|e| {
        let name = &build.name;
        crate::scheduler::log(&format!("{repo}: cannot read the logs of {name}: {e:#}"));
        Vec::new()
    });
    body(build, &project.base_branch, &jobs)
}

/// Whether the build of `ticket` passes after all, once that is known: its failed
/// jobs get a second try, as those of a pull request do. A newer run of the same
/// CI workflow decides as well. The ticket takes the logs of the last failure.
///
/// One request, two when it starts the jobs.
async fn second_try(
    svc: &Services,
    project: &ProjectSettings,
    ticket: &mut Ticket,
) -> Result<Option<bool>> {
    let workflow = ticket.build().context("no build to try again")?.workflow;
    let builds = svc.forge.builds(&ticket.repo, &project.base_branch).await?;
    // Gone from the list, as when somebody deleted the CI workflow or its run:
    // whoever works on it sees what is left.
    let Some(build) = builds.into_iter().find(|b| b.workflow == workflow) else {
        return Ok(Some(false));
    };
    match build.result {
        BuildResult::Open => return Ok(None),
        BuildResult::Passed => {
            if let Some(about) = ticket.build_mut() {
                about.passed = true;
            }
            return Ok(Some(true));
        }
        BuildResult::Failed if build.id == ticket.number => {
            if awaited(svc, ticket, &build).await? {
                return Ok(None);
            }
        }
        BuildResult::Failed => {}
    }
    ticket.body = read(svc, project, &build).await;
    if let Some(about) = ticket.build_mut() {
        about.commit = build.commit;
        about.url = build.url;
    }
    Ok(Some(false))
}

/// Whether the failed jobs of `build` are still to run a second time. Starts
/// them when they can.
async fn awaited(svc: &Services, ticket: &Ticket, build: &Build) -> Result<bool> {
    match next(build.run, asked(svc, ticket, build.id)?, Utc::now()) {
        Next::Fix => return Ok(false),
        Next::Wait => return Ok(true),
        Next::Rerun if svc.below_write(&ticket.repo).await => return Ok(false),
        Next::Rerun => {}
    }
    match start_again(svc, ticket, &build.commit, build.id).await {
        Err(e) if refused(&e) => {
            rerun::report_skipped(svc, ticket, &format!("{e:#}"))?;
            Ok(false)
        }
        result => result.map(|()| true),
    }
}

/// See how the second try of a ticket that waits for it went, and let the ticket
/// go on once it is over.
pub(crate) async fn poll(svc: &Services, mut ticket: Ticket) -> Result<()> {
    let project = svc
        .settings
        .project(&ticket.repo)
        .context("unknown project")?;
    let Some(passed) = second_try(svc, project, &mut ticket).await? else {
        return Ok(());
    };
    // The run says which state follows. A step that no job marked as waiting
    // yet runs again, and finds the same.
    ticket.state = State::Implementing;
    ticket.reason = None;
    let state = ("STATE", json!({ "from": State::Waiting }));
    go_on(svc, &mut ticket, state, |t| end_retry(svc, t, passed))
}

impl Job<'_> {
    /// Whether the build passes after all; none while its second try runs.
    pub(super) async fn retry_build(&mut self) -> Result<Option<bool>> {
        let result = second_try(self.svc, self.project, &mut self.ticket).await?;
        self.save()?;
        Ok(result)
    }

    /// Open the issue about the build, with `labels`, and give back its number.
    /// `why` is what kept an earlier step from fixing the build; an issue that is
    /// there already gets it as a comment.
    pub(super) async fn report_build(
        &mut self,
        why: Option<&str>,
        labels: &[String],
    ) -> Result<u64> {
        let Some(build) = self.ticket.build() else {
            return Err(blocked("the ticket is not about a failed build"));
        };
        let number = match (build.issue, why) {
            (Some(known), None) => known,
            (Some(known), Some(why)) => {
                self.svc.comment(&self.ticket, &unfixed(why)).await?;
                known
            }
            (None, _) => self.open_issue(why).await?,
        };
        for label in labels {
            self.label_report(label).await;
        }
        Ok(number)
    }

    async fn open_issue(&mut self, why: Option<&str>) -> Result<u64> {
        let end = why.map_or_else(|| WANTED.to_owned(), unfixed);
        let (repo, title) = (&self.ticket.repo, &self.ticket.title);
        let text = format!("{}\n{end}\n", self.ticket.body);
        let number = self.svc.forge.open_issue(repo, title, &text).await?;
        if let Some(build) = self.ticket.build_mut() {
            build.issue = Some(number);
        }
        // Before its labels, which bring it to the intake: the intake leaves it to this ticket.
        self.save()?;
        self.event("BUILD_REPORTED", &json!({ "issue": number }))?;
        self.log(&format!("opened #{number} about the build"));
        Ok(number)
    }

    /// A label that cannot be added is on the ticket's history: without it, the
    /// intake may not take the issue.
    async fn label_report(&mut self, label: &str) {
        if self.svc.cannot_label(&self.ticket).await {
            let why = anyhow::anyhow!("the account may not add labels");
            note_label_skipped(self.svc, &self.ticket, label, &why);
        } else {
            try_label(self.svc, &mut self.ticket, label).await;
        }
    }
}

fn unfixed(why: &str) -> String {
    let quoted = why.trim().replace('\n', "\n> ");
    format!("Amaru could not fix this build:\n\n> {quoted}")
}

/// What failed, and where.
fn body(build: &Build, branch: &str, jobs: &[FailedJob]) -> String {
    let tries = match build.run.attempt {
        1 => "Its failed jobs did not run a second time.".to_owned(),
        n => format!("It failed in attempt {n} too."),
    };
    let mut text = format!(
        "The workflow **{}** fails on `{branch}`, at commit {}: {}\n\n{tries}\n",
        build.name, build.commit, build.url
    );
    for job in jobs {
        text.push_str(&format!("\n### [{}]({})\n", job.name, job.url));
        let log = excerpt(&job.log);
        if !log.is_empty() {
            let fence = fence(&log);
            text.push_str(&format!("\n{fence}text\n{log}\n{fence}\n"));
        }
    }
    text
}

/// The end of a job's log up to its last error: the steps that clean up come
/// after it. Without the time of each line and the colours.
fn excerpt(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    let last = lines.iter().rposition(|l| l.contains("##[error]"));
    let end = last.map_or(lines.len(), |i| i + 1);
    let plain: Vec<String> = lines[..end].iter().map(|l| plain(l)).collect();
    tail(plain.join("\n").trim(), LOG_BYTES)
}

fn plain(line: &str) -> String {
    let line = line.trim_start_matches('\u{feff}');
    let line = match line.split_once(' ') {
        Some((time, rest)) if DateTime::parse_from_rfc3339(time).is_ok() => rest,
        _ => line,
    };
    let mut text = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // `ESC [ ... letter`, which sets a colour.
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            text.push(c);
        }
    }
    text
}

/// A code fence that nothing in `text` closes.
fn fence(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_log_up_to_its_last_error() {
        let log = "\u{feff}2026-12-27T07:19:07.05Z \u{1b}[1m\u{1b}[91merror\u{1b}[0m: test failed\n\
                   2026-12-27T07:19:07.06Z ##[error]Process completed with exit code 2.\n\
                   2026-12-27T07:19:08.00Z Post job cleanup.\n";
        let expected = "error: test failed\n##[error]Process completed with exit code 2.";
        assert_eq!(excerpt(log), expected);
        assert_eq!(excerpt("no error here\n"), "no error here");
        assert!(excerpt(&"é".repeat(LOG_BYTES)).len() <= LOG_BYTES);
    }

    #[test]
    fn the_issue_tells_nobody_what_to_do() {
        let build = Build {
            workflow: 1,
            name: "Nightly".into(),
            id: 7,
            run: crate::forge::CiRun {
                status: crate::forge::CiStatus::Completed,
                attempt: 1,
            },
            result: BuildResult::Failed,
            commit: "abc".into(),
            url: "the page".into(),
            created_at: String::new(),
        };
        let text = body(&build, "main", &[]);
        for posted in [WANTED, &text, &unfixed("no runner has a GPU")] {
            crate::testing::assert_indicative(posted);
        }
    }

    #[test]
    fn a_log_cannot_close_its_fence() {
        assert_eq!(fence("plain"), "```");
        assert_eq!(fence("a ```` b"), "`````");
    }
}
