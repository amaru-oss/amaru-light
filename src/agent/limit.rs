//! Usage limits: telling one from another failure in what a CLI reports,
//! and reading when it resets.
//!
//! Claude Code says `You've hit your 5-hour limit · resets 8:40pm (UTC)`,
//! Codex `You've hit your usage limit. … or try again at Dec 20th, 2026 3:40
//! PM.` Some limits, such as a monthly spend limit, name no time.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};

/// The account a turn ran on has no usage left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    /// What the CLI said.
    pub message: String,
    /// When it resets, if the CLI said so in a way that could be read.
    pub resets_at: Option<DateTime<Utc>>,
}

/// The longest window a limit has is a month. A time further away was
/// misread, and must not stop an account for that long.
const LONGEST: Duration = Duration::days(35);

/// A session limit resets within five hours; a few minutes for rounding.
const SESSION: Duration = Duration::minutes(5 * 60 + 5);

/// How long after its reset a limit is still taken for one that just reset,
/// not for tomorrow's: the message and the clocks are not exact.
const JUST_PASSED: Duration = Duration::minutes(10);

/// Lower case, with the typographic apostrophe Codex writes made plain.
fn plain(text: &str) -> String {
    text.replace('\u{2019}', "'").to_lowercase()
}

/// The limit in the error text of a Claude Code turn. An API error that only
/// asks to slow down (`API Error: 429 …`) is not one: it passes by itself.
pub(super) fn claude(text: &str, now: DateTime<Utc>) -> Option<Limit> {
    let line = plain(text.trim().lines().next()?);
    let hit = line.starts_with("you've hit your") && line.contains("limit");
    let reached = line.starts_with("claude ai usage limit reached")
        || (line.contains("limit reached") && line.contains("resets"));
    (hit || reached).then(|| limit(text, now))
}

/// The limit in the error message of a Codex turn.
pub(super) fn codex(text: &str, now: DateTime<Utc>) -> Option<Limit> {
    let line = plain(text);
    let hit = line.contains("usage limit") || line.contains("rate limit");
    hit.then(|| limit(text, now))
}

fn limit(text: &str, now: DateTime<Utc>) -> Limit {
    Limit {
        message: text.trim().to_owned(),
        resets_at: resets_at(&plain(text), now),
    }
}

/// A reset given in Unix seconds, when it makes sense.
pub(super) fn from_epoch(seconds: i64, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    sensible(DateTime::from_timestamp(seconds, 0)?, now, LONGEST)
}

fn sensible(at: DateTime<Utc>, now: DateTime<Utc>, within: Duration) -> Option<DateTime<Utc>> {
    (at > now && at <= now + within).then_some(at)
}

/// When a limit resets, from its message in lower case.
fn resets_at(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let after = |mark: &str| text.split_once(mark).map(|(_, rest)| rest.trim_start());
    // `…limit reached|1749924000`, from older versions of Claude Code.
    if let Some(at) = after("limit reached|") {
        let digits: String = at.chars().take_while(char::is_ascii_digit).collect();
        return from_epoch(digits.parse().ok()?, now);
    }
    // Just past its reset, a session limit's time of day would read as
    // tomorrow's: no time is better than one a day off.
    let session = text.contains("5-hour") || text.contains("session limit");
    let within = if session { SESSION } else { LONGEST };
    if let Some(rest) = after("try again in").or_else(|| after("resets in")) {
        return sensible(now + span(rest)?, now, within);
    }
    let rest = after("resets").or_else(|| after("try again at"))?;
    let at = if rest.contains("(utc)") || rest.contains("(gmt)") {
        moment(rest, &now)
    } else {
        // The CLI writes the time zone of this machine, which it shares.
        moment(rest, &now.with_timezone(&Local))
    };
    sensible(at?, now, within)
}

/// What a CLI said about a limit, without the part that says when it resets:
/// `You've hit your 5-hour limit`. For messages that give the reset
/// themselves, in the time zone of the settings and not in the CLI's.
pub fn without_reset(message: &str) -> String {
    // Keeps the byte positions, unlike `to_lowercase`.
    let lower = message.to_ascii_lowercase();
    let marks = ["resets", "try again at", "try again in"];
    let epoch = lower
        .find("limit reached|")
        .map(|at| at + "limit reached".len());
    let first = marks.iter().filter_map(|mark| lower.find(mark)).min();
    let Some(start) = epoch.or(first) else {
        return message.to_owned();
    };
    // It ends with its sentence, its line or before the next separator. The
    // period in `1m30.5s` ends nothing.
    let rest = &message[start..];
    let end = ["\n", ". ", ".\n", " · ", " ∙ "]
        .iter()
        .filter_map(|mark| rest.find(mark))
        .min()
        .unwrap_or_else(|| rest.trim_end_matches('.').len());
    let mut tail = &rest[end..];
    let mut head = message[..start].trim_end_matches(SEPARATORS);
    // `Upgrade to Pro or try again at …`, `Please try again in …`.
    for word in [" or", " please"] {
        let at = head.len().saturating_sub(word.len());
        if head.get(at..).is_some_and(|w| w.eq_ignore_ascii_case(word)) {
            head = head[..at].trim_end_matches(SEPARATORS);
        }
    }
    // The whole sentence went: so does its period.
    if head.ends_with('.') {
        tail = tail.strip_prefix('.').unwrap_or(tail);
    }
    format!("{head}{tail}").trim().to_owned()
}

/// What may stand between a message and the time its limit resets.
const SEPARATORS: [char; 8] = [' ', '·', '∙', '•', '|', ',', ';', '('];

/// `4 days 3 hours 20 minutes`, `1h12m`, `11.054s`: how long until then.
fn span(text: &str) -> Option<Duration> {
    let mut rest = text;
    let mut seconds = 0.0;
    loop {
        rest = rest.trim_start_matches([' ', ',']);
        let digits = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let Ok(n) = rest[..digits].parse::<f64>() else {
            break;
        };
        rest = rest[digits..].trim_start();
        let letters = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let unit = match &rest[..letters] {
            "ms" => 0.001,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600.0,
            "d" | "day" | "days" => 86_400.0,
            _ => return None,
        };
        seconds += n * unit;
        rest = &rest[letters..];
    }
    let span = std::time::Duration::try_from_secs_f64(seconds.ceil()).ok()?;
    Duration::from_std(span).ok().filter(|s| !s.is_zero())
}

/// What a message says before the time of day.
#[derive(Default)]
struct Day {
    month: Option<u32>,
    day: Option<u32>,
    year: Option<i32>,
}

/// The next time `text` names: `8:40pm (utc)`, `dec 20, 3pm`, `dec 20th,
/// 2026 3:40 pm`. A time of day that is past today is tomorrow's, unless it
/// only just passed: then the limit most likely just reset, and there is none.
fn moment<Tz: TimeZone>(text: &str, now: &DateTime<Tz>) -> Option<DateTime<Utc>> {
    let words: Vec<&str> = text
        .split_whitespace()
        .map(|w| w.trim_matches([',', '.', '(', ')', ';']))
        .collect();
    let mut day = Day::default();
    for (i, word) in words.iter().enumerate() {
        if matches!(*word, "" | "at" | "on") || day.takes(word) {
            continue;
        }
        let time = time_of_day(word, words.get(i + 1).copied())?;
        return day.at(time, now);
    }
    None
}

impl Day {
    /// Whether `word` is part of the date.
    fn takes(&mut self, word: &str) -> bool {
        const MONTHS: [&str; 12] = [
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ];
        if let Some(n) = MONTHS.iter().position(|m| word.starts_with(m)) {
            self.month = u32::try_from(n + 1).ok();
            return true;
        }
        if self.month.is_none() {
            return false;
        }
        let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        match (&word[digits.len()..], digits.len()) {
            ("" | "st" | "nd" | "rd" | "th", 1..=2) if self.day.is_none() => {
                self.day = digits.parse().ok();
                self.day.is_some()
            }
            ("", 4) if self.day.is_some() => {
                self.year = digits.parse().ok();
                self.year.is_some()
            }
            _ => false,
        }
    }

    /// `time` on this day, else the next time it comes; none when it just
    /// passed.
    fn at<Tz: TimeZone>(&self, time: NaiveTime, now: &DateTime<Tz>) -> Option<DateTime<Utc>> {
        let on = |date: NaiveDate| {
            let local = now.timezone().from_local_datetime(&date.and_time(time));
            Some(local.earliest()?.with_timezone(&Utc))
        };
        let today = now.date_naive();
        let (first, next) = match (self.month, self.day) {
            (Some(month), Some(day)) => {
                let year = self.year.unwrap_or_else(|| today.year());
                let first = NaiveDate::from_ymd_opt(year, month, day)?;
                (first, NaiveDate::from_ymd_opt(year + 1, month, day))
            }
            _ => (today, today.succ_opt()),
        };
        let first = on(first)?;
        if first > now.with_timezone(&Utc) || self.year.is_some() {
            return Some(first);
        }
        if first > now.with_timezone(&Utc) - JUST_PASSED {
            return None;
        }
        on(next?)
    }
}

/// `8:40pm`, `8pm`, `15:40`, or `3:40` with `pm` as the next word.
fn time_of_day(word: &str, next: Option<&str>) -> Option<NaiveTime> {
    let half = |w: &str| match w {
        "am" => Some(0),
        "pm" => Some(12),
        _ => None,
    };
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &word[digits.len()..];
    let half = if suffix.is_empty() {
        next.and_then(half)
    } else {
        Some(half(suffix)?)
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse().ok()?),
        // A bare number is a time only with am or pm.
        None => (digits.parse().ok().filter(|_| half.is_some())?, 0),
    };
    let hour = match half {
        Some(half) if (1..=12).contains(&hour) => hour % 12 + half,
        Some(_) => return None,
        None => hour,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn reset(text: &str, now: &str) -> Option<DateTime<Utc>> {
        claude(text, utc(now)).unwrap().resets_at
    }

    #[test]
    fn reads_a_time_of_day() {
        let now = "2026-12-15T17:33:59Z";
        let text = "You've hit your 5-hour limit · resets 8:40pm (UTC)";
        assert_eq!(reset(text, now), Some(utc("2026-12-15T20:40:00Z")));
        let text = "You've hit your limit · resets 8pm (UTC)";
        assert_eq!(reset(text, now), Some(utc("2026-12-15T20:00:00Z")));
        let text = "5-hour limit reached ∙ resets 20:15 (UTC)";
        assert_eq!(reset(text, now), Some(utc("2026-12-15T20:15:00Z")));
        let text = "You've hit your limit · resets 12am (UTC)";
        assert_eq!(reset(text, now), Some(utc("2026-12-16T00:00:00Z")));
    }

    #[test]
    fn a_time_that_is_past_today_is_tomorrows() {
        let text = "You've hit your 5-hour limit · resets 1:40am (UTC)";
        assert_eq!(
            reset(text, "2026-12-31T23:46:55Z"),
            Some(utc("2027-01-01T01:40:00Z"))
        );
        let text = "You've hit your weekly limit · resets 8:40pm (UTC)";
        assert_eq!(
            reset(text, "2026-12-15T21:00:00Z"),
            Some(utc("2026-12-16T20:40:00Z"))
        );
    }

    /// A 5-hour limit cannot reset tomorrow evening: its reset just passed.
    #[test]
    fn a_session_limit_never_waits_a_day() {
        let text = "You've hit your 5-hour limit · resets 8:40pm (UTC)";
        assert_eq!(reset(text, "2026-12-15T20:40:10Z"), None);
    }

    /// Any limit may have reset just now, also one that does not say its kind.
    #[test]
    fn a_time_that_just_passed_is_not_tomorrows() {
        let text = "You've hit your limit · resets 8pm (UTC)";
        assert_eq!(reset(text, "2026-12-15T20:00:10Z"), None);
        assert_eq!(reset(text, "2026-12-15T20:09:00Z"), None);
        assert_eq!(
            reset(text, "2026-12-15T20:11:00Z"),
            Some(utc("2026-12-16T20:00:00Z"))
        );
    }

    #[test]
    fn reads_a_date() {
        let now = "2026-12-28T12:00:00Z";
        let text = "You've hit your weekly limit · resets Jan 2, 3pm (UTC)";
        assert_eq!(reset(text, now), Some(utc("2027-01-02T15:00:00Z")));
        let text = "You've hit your weekly limit · resets Dec 30 at 10:30am (UTC)";
        assert_eq!(reset(text, now), Some(utc("2026-12-30T10:30:00Z")));
        // Yesterday's date is not next year's.
        let text = "You've hit your weekly limit · resets Dec 27, 3pm (UTC)";
        assert_eq!(reset(text, now), None);
    }

    #[test]
    fn reads_the_older_epoch_form() {
        let now = "2026-12-15T17:00:00Z";
        let at = utc("2026-12-15T20:00:00Z");
        let text = format!("Claude AI usage limit reached|{}", at.timestamp());
        assert_eq!(reset(&text, now), Some(at));
    }

    #[test]
    fn a_limit_without_a_time_is_still_a_limit() {
        let now = "2026-12-15T17:00:00Z";
        for text in [
            "You've hit your org's monthly spend limit",
            "You've hit your limit · resets soon",
            "You've hit your limit · resets 25:99 (UTC)",
        ] {
            assert_eq!(reset(text, now), None, "{text}");
        }
    }

    #[test]
    fn other_errors_are_not_limits() {
        let now = utc("2026-12-15T17:00:00Z");
        for text in [
            "",
            "API Error: 429 rate_limit_error",
            "No conversation found with session ID: 10532d64",
            "The test asserts \"You've hit your limit\"",
            "Reached the limit of 50 turns",
        ] {
            assert_eq!(claude(text, now), None, "{text}");
        }
        assert_eq!(codex("quota exceeded", now), None);
        assert_eq!(codex("stream disconnected", now), None);
    }

    /// Codex writes the machine's own time, without naming the zone.
    #[test]
    fn reads_codex_messages() {
        let now = Local.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let read = |text: &str| codex(text, now.with_timezone(&Utc)).unwrap().resets_at;
        let at = |d, h, m| {
            let at = Local.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap();
            Some(at.with_timezone(&Utc))
        };
        let text = "You\u{2019}ve hit your usage limit. Upgrade to Pro or try again at 3:45 PM.";
        assert_eq!(read(text), at(15, 15, 45));
        let text = "You\u{2019}ve hit your usage limit. Try again at Dec 20th, 2026 9:05 AM.";
        assert_eq!(read(text), at(20, 9, 5));
        let text = "You've hit your usage limit. Try again in 1 day 3 hours 20 minutes.";
        assert_eq!(read(text), at(16, 15, 20));
        let text = "Rate limit reached for gpt-5. Please try again in 1m30.5s. Visit x";
        let soon = now.with_timezone(&Utc) + Duration::seconds(91);
        assert_eq!(read(text), Some(soon));
        assert_eq!(read("You've hit your usage limit."), None);
    }

    #[test]
    fn leaves_only_the_reset_out_of_what_claude_code_says() {
        let said = |rest: &str| without_reset(&format!("You've hit your 5-hour limit{rest}"));
        let hit = "You've hit your 5-hour limit";
        assert_eq!(said(""), hit);
        assert_eq!(said(" · resets 8:40pm (UTC)"), hit);
        assert_eq!(said(" · resets Jan 2, 3pm (America/Sao_Paulo)"), hit);
        let more = said(" · resets 8pm (UTC) · /upgrade for more");
        assert_eq!(more, format!("{hit} · /upgrade for more"));
        let more = said(" · resets 8pm (UTC)\n/upgrade for more");
        assert_eq!(more, format!("{hit}\n/upgrade for more"));
        // Older versions.
        let old = without_reset("5-hour limit reached ∙ resets 20:15");
        assert_eq!(old, "5-hour limit reached");
        let old = without_reset("Claude AI usage limit reached|1749924000");
        assert_eq!(old, "Claude AI usage limit reached");
    }

    #[test]
    fn leaves_only_the_reset_out_of_what_codex_says() {
        let said = |rest: &str| without_reset(&format!("You\u{2019}ve hit your limit. {rest}"));
        let hit = "You\u{2019}ve hit your limit.";
        assert_eq!(said("Try again at Dec 20th, 2026 9:05 AM."), hit);
        assert_eq!(
            said("Upgrade to Pro or try again at 3:45 PM."),
            format!("{hit} Upgrade to Pro.")
        );
        assert_eq!(
            said("Please try again in 1m30.5s. Visit x"),
            format!("{hit} Visit x")
        );
    }

    #[test]
    fn a_time_too_far_away_was_misread() {
        let now = utc("2026-12-15T17:00:00Z");
        assert!(from_epoch(now.timestamp() + 60, now).is_some());
        assert_eq!(from_epoch(now.timestamp() - 60, now), None);
        assert_eq!(from_epoch(now.timestamp() + 90 * 86_400, now), None);
    }
}
