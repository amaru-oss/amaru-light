#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::expect_used, clippy::disallowed_methods)
)]
//! What the crates of Amaru Light share: child processes, commands that an
//! operator follows, npm, HTTP, the log and locks.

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

/// Lock a mutex, taking it back from a holder that panicked: these hold
/// plain maps and lists that one update cannot leave half-changed, and
/// failing every later lock would stop the scheduler for good.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
