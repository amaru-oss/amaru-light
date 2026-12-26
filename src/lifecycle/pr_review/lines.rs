//! What reviewers say about single lines: next to the line where GitHub takes
//! it, and in the text of the review where it does not.

use super::{MAX_REVIEW, closing_fence, cut, round::Written};
use crate::{forge::LineNote, worktree::Shown};

/// `text` followed by `comments`, each under the lines it is about.
pub(super) fn listed(text: &str, comments: &[LineNote]) -> String {
    let text = text.trim();
    let mut out = format!("{text}{}", closing_fence(text));
    for c in comments {
        let first = c.start_line.map_or_else(String::new, |n| format!("{n}-"));
        let body = c.body.trim();
        out.push_str(&format!(
            "\n\n### `{}:{first}{}`\n\n{body}{}",
            c.path,
            c.line,
            closing_fence(body)
        ));
    }
    out
}

/// `note` as GitHub takes it, which wants the first of several lines before
/// the last and no first line for a single one.
fn tidied(mut note: LineNote) -> LineNote {
    note.path = note.path.trim_start_matches("./").to_owned();
    let start = note.start_line.unwrap_or(note.line);
    let (first, last) = (start.min(note.line), start.max(note.line));
    note.line = last;
    note.start_line = (first < last).then_some(first);
    note
}

/// The review `text` and the comments that go next to their lines. The rest
/// become part of the text: GitHub refuses a review with a comment on a line
/// that the diff does not show. When that is not known, GitHub has to say.
pub(super) fn sorted(
    text: &str,
    comments: Vec<LineNote>,
    shown: Option<&Shown>,
) -> (String, Vec<LineNote>) {
    let fits = |c: &LineNote| {
        let lines = c.start_line.unwrap_or(c.line)..=c.line;
        shown.is_none_or(|s| s.has(&c.path, &lines))
    };
    let comments = comments.into_iter().map(tidied);
    let (on_lines, others): (Vec<_>, Vec<_>) = comments.partition(fits);
    let text = if others.is_empty() {
        text.to_owned()
    } else {
        listed(text, &others)
    };
    (text, on_lines)
}

/// Every comment of a round's reviewers. Each says who wrote it when there
/// are several.
pub(super) fn of_round(written: &[Written]) -> Vec<LineNote> {
    let several = written.len() > 1;
    let by = |w: &Written, c: &LineNote| {
        let who = if several {
            format!("**{}**\n\n", w.name)
        } else {
            String::new()
        };
        let body = cut(&format!("{who}{}", c.body.trim()), MAX_REVIEW);
        LineNote { body, ..c.clone() }
    };
    let all = written.iter();
    all.flat_map(|w| w.comments.iter().map(move |c| by(w, c)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start_line: Option<u64>, line: u64) -> LineNote {
        LineNote {
            path: "./a.rs".into(),
            line,
            start_line,
            body: "```rust\nlet x;".into(),
        }
    }

    #[test]
    fn a_range_starts_with_its_first_line() {
        for (given, wanted) in [
            ((None, 4), (None, 4)),
            ((Some(4), 4), (None, 4)),
            ((Some(2), 4), (Some(2), 4)),
            ((Some(4), 2), (Some(2), 4)),
        ] {
            let (text, notes) = sorted("Text", vec![note(given.0, given.1)], None);
            assert_eq!((notes[0].start_line, notes[0].line), wanted);
            assert_eq!((notes[0].path.as_str(), text.as_str()), ("a.rs", "Text"));
        }
    }

    #[test]
    fn a_listed_comment_does_not_run_into_the_next() {
        let comments = [note(Some(2), 4), note(None, 9)];
        let code = "```rust\nlet x;\n```";
        assert_eq!(
            listed("```\ncut", &comments),
            format!("```\ncut\n```\n\n### `./a.rs:2-4`\n\n{code}\n\n### `./a.rs:9`\n\n{code}")
        );
    }
}
