#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
//! Amaru Runtime, the successor of the Amaru Light daemon. It keeps secrets,
//! projects, the policy and workflows for its operator; it does no work yet.
//!
//! Dependencies point inward, and `tests/boundary.rs` checks the first rule:
//!
//! - `domain` knows no other module, no I/O and no framework;
//! - `store`, `api`, `scheduler` and `adapters` know `domain`, not each other;
//! - `graph` knows `domain`: a workflow graph of the contract, and what it means;
//! - `compose` is the only place that builds them and connects them.

pub mod adapters;
pub mod api;
pub mod compose;
pub mod domain;
pub mod graph;
pub mod scheduler;
pub mod settings;
pub mod store;
