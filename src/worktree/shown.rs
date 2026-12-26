//! Which lines of the changed files a diff shows. A review can comment only on
//! these.

use super::GIT_TIMEOUT;
use crate::process;
use anyhow::{Result, bail};
use std::{ops::RangeInclusive, path::Path};

/// The lines a diff shows, numbered as after the change: one range for each
/// hunk of a file, with the unchanged lines around it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    hunks: Vec<(String, RangeInclusive<u64>)>,
    /// The file the lines read now belong to; `None` for one that is gone or
    /// whose name Git has to quote.
    file: Option<String>,
    /// Whether the lines read now are the head of a file's part. A changed line
    /// can look like one of it.
    head: bool,
}

impl Shown {
    /// Whether one hunk of `path` shows all the `lines`.
    pub fn has(&self, path: &str, lines: &RangeInclusive<u64>) -> bool {
        let mut hunks = self.hunks.iter().filter(|(file, _)| file == path);
        hunks.any(|(_, hunk)| hunk.contains(lines.start()) && hunk.contains(lines.end()))
    }

    /// Take in the next line of the diff.
    fn read(&mut self, line: &str) {
        if line.starts_with("diff --git ") {
            self.head = true;
            self.file = None;
        } else if let Some(hunk) = line.strip_prefix("@@ ") {
            self.head = false;
            if let (Some(file), Some(lines)) = (&self.file, new_lines(hunk)) {
                self.hunks.push((file.clone(), lines));
            }
        } else if self.head
            && let Some(name) = line.strip_prefix("+++ b/")
        {
            // Git ends a name that has a space with a tab.
            self.file = Some(name.trim_end_matches('\t').to_owned());
        }
    }
}

/// The lines after the change of the hunk `-1,4 +1,6 @@ ...`; `None` when
/// nothing is left of them.
fn new_lines(hunk: &str) -> Option<RangeInclusive<u64>> {
    let new = hunk.split(' ').nth(1)?.strip_prefix('+')?;
    let (start, count) = new.split_once(',').unwrap_or((new, "1"));
    let (start, count): (u64, u64) = (start.parse().ok()?, count.parse().ok()?);
    (count > 0).then(|| start..=start + count - 1)
}

/// The arguments of `git` for a diff as GitHub draws it, whatever the operator's
/// Git settings say.
const DIFF: [&str; 12] = [
    "-c",
    "core.quotePath=off",
    "diff",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--diff-algorithm=default",
    "--find-renames",
    "--unified=3",
    "--inter-hunk-context=0",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// The lines that the diff of `head` since it forked from `base` shows.
pub(super) async fn shown(worktree: &Path, base: &str, head: &str) -> Result<Shown> {
    let range = format!("{base}...{head}");
    let args = DIFF.iter().copied().chain([range.as_str()]);
    let spec = process::Spec {
        program: "git".into(),
        args: args.map(str::to_owned).collect(),
        cwd: worktree.to_path_buf(),
        timeout: GIT_TIMEOUT,
        // Only line numbers and paths are read; a path with a replaced byte
        // matches no comment.
        lossy: true,
        ..process::Spec::default()
    };
    let mut shown = Shown::default();
    let output = process::run(&spec, None, &mut |line| shown.read(line)).await?;
    if !output.success() {
        let (exit, why) = (output.exit, output.stderr.trim());
        bail!("git diff {range} failed ({exit:?}): {why}");
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_shows_the_changed_lines_and_those_around_them() {
        let diff = "diff --git a/src/a b.rs b/src/a b.rs\n\
            --- a/src/a b.rs\t\n+++ b/src/a b.rs\t\n\
            @@ -1,3 +1,4 @@\n a\n+b\n c\n d\n\
            @@ -20,2 +21 @@ fn x() {\n--- old\n+++ b/fake.rs\n\
            diff --git a/gone.rs b/gone.rs\ndeleted file mode 100644\n\
            --- a/gone.rs\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n\
            diff --git a/new.rs b/new.rs\n--- /dev/null\n+++ b/new.rs\n\
            @@ -0,0 +1,2 @@\n+a\n+b\n";
        let mut shown = Shown::default();
        diff.lines().for_each(|line| shown.read(line));
        let hunk = |path: &str, lines| (path.to_owned(), lines);
        assert_eq!(
            shown.hunks,
            [
                hunk("src/a b.rs", 1..=4),
                hunk("src/a b.rs", 21..=21),
                hunk("new.rs", 1..=2)
            ]
        );
        assert!(shown.has("src/a b.rs", &(2..=4)));
        assert!(!shown.has("src/a b.rs", &(4..=21)), "in two hunks");
        assert!(!shown.has("src/a b.rs", &(5..=5)));
        assert!(!shown.has("other.rs", &(1..=1)));
    }
}
