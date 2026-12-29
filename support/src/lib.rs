#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::expect_used, clippy::disallowed_methods)
)]
//! What the crates of Amaru Light share: child processes, commands that an
//! operator follows, npm, bun, HTTP, the log and locks.

pub mod bun;
pub mod disk;
pub mod http;
pub mod npm;
pub mod process;
pub mod terminal;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The time now, as an RFC 3339 string.
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Write one line to the daemon's log.
pub fn log(message: &str) {
    eprintln!("{} {message}", now());
}

/// `text` with the email addresses taken out, for the log and for what a person
/// may pass on: what an agent CLI says of its sign-in, and the name of an account,
/// which can be its email.
pub fn without_emails(text: &str) -> String {
    let is_email = |word: &str| {
        let parts = word.split_once('@');
        parts.is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
    };
    text.split_inclusive(char::is_whitespace)
        .map(|part| {
            let word = part.trim_end();
            if is_email(word) {
                format!("[email hidden]{}", &part[word.len()..])
            } else {
                part.to_owned()
            }
        })
        .collect()
}

/// Lock a mutex, taking it back from a holder that panicked: these hold
/// plain maps and lists that one update cannot leave half-changed, and
/// failing every later lock would stop the scheduler for good.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
