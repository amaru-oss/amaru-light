//! Plugins: the WebAssembly files that run as steps of a workflow.
//!
//! - [`manifest`]: what a plugin file says about itself.
//! - [`protocol`]: what the daemon and the process that runs a plugin tell
//!   each other.
//! - [`sandbox`]: that process.
//!
//! A plugin runs in a process of its own, which gets no secret, no
//! environment and no files. All it can do is ask the daemon to write a log
//! line or send a request, and the daemon decides (`src/plugins/` there).

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod manifest;
pub mod protocol;
pub mod sandbox;
#[cfg(feature = "stand-in")]
pub mod stand_in;
