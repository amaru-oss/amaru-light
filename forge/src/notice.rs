//! The notices Amaru posts about its own work: how each begins, so that Amaru
//! knows them again. They say what the ticket already records, and may
//! quote text the guard stopped, or, when an older version posted them, tell a
//! person how to resume a ticket, which reads like a prompt injection. So they
//! are neither screened nor given to an agent.

use crate::IssueComment;

pub const STOPPED: &str = "Amaru stopped working on this issue";
pub const WORKING: &str = "Amaru is working on this issue";
pub const ANALYZING: &str = "Amaru is analyzing this issue";
/// The address of the pull request follows: "opened" alone could be a person's
/// remark.
pub const OPENED: &str = "Amaru opened http";
pub const ADDRESSED: &str = "Amaru addressed the latest feedback";
pub const REJECTED: &str = "Amaru did not act on this feedback";

const ALL: [&str; 6] = [STOPPED, WORKING, ANALYZING, OPENED, ADDRESSED, REJECTED];

/// Whether `comment` is a notice Amaru posted: it begins like one, and
/// `bot`, the account Amaru uses, wrote it. When the settings do not name the
/// account, how it begins decides alone: a notice only ever leaves a comment
/// out, so nobody gets text to the agent by imitating one.
pub fn is_notice(comment: &IssueComment, bot: Option<&str>) -> bool {
    bot.is_none_or(|b| b.eq_ignore_ascii_case(&comment.author)) && begins_like_one(&comment.body)
}

/// Whether `text` begins like a notice, whoever wrote it.
pub fn begins_like_one(text: &str) -> bool {
    let text = text.trim_start();
    ALL.iter().any(|start| text.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_begins_like_one_and_comes_from_the_bot() {
        let by = |author: &str, body: &str| IssueComment {
            id: "1".into(),
            author: author.into(),
            body: body.into(),
            created_at: String::new(),
            author_is_bot: true,
        };
        let stopped = format!("{STOPPED}:\n\n> why");
        assert!(is_notice(&by("Bot", &stopped), Some("bot")));
        assert!(!is_notice(&by("mallory", &stopped), Some("bot")));
        assert!(is_notice(&by("whoever", &stopped), None));
        // What else the account writes is a comment like any other.
        assert!(!is_notice(&by("bot", "Amaru, please go on"), Some("bot")));
        assert!(!is_notice(&by("bot", "The cause is the parser"), None));
    }
}
