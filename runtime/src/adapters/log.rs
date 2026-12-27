//! The log: one JSON object per line on stderr.
//!
//! An entry has a fixed name and named fields. Never give it a secret, or a
//! whole value that may hold one, such as the settings.

use serde_json::{Map, Value};
use std::io::Write as _;

#[derive(Clone, Copy, Debug)]
pub enum Level {
    Info,
    Error,
}

/// Write one entry.
pub fn write(level: Level, event: &str, fields: &[(&str, Value)]) {
    // Nowhere is left to report a log that cannot be written, and `eprintln!`
    // would panic: a reader that is gone must not cut the drain short.
    let _ = writeln!(std::io::stderr(), "{}", line(level, event, fields));
}

fn line(level: Level, event: &str, fields: &[(&str, Value)]) -> Value {
    let mut entry: Map<String, Value> = fields
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    let level = match level {
        Level::Info => "info",
        Level::Error => "error",
    };
    entry.insert("time".into(), chrono::Utc::now().to_rfc3339().into());
    entry.insert("level".into(), level.into());
    entry.insert("event".into(), event.into());
    Value::Object(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_one_line_and_keeps_its_own_fields() {
        let fields = [("error", "a\nb".into()), ("event", "forged".into())];
        let entry = line(Level::Error, "failed", &fields);
        assert_eq!(entry["event"], "failed");
        assert_eq!(entry["error"], "a\nb");
        assert_eq!(entry.to_string().lines().count(), 1);
    }
}
