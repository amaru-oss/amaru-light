//! Project workflows: graphs of steps a project defines and the lifecycle
//! engine runs. The daemon and `amaru-runtime` both use this crate, so that a
//! graph means the same in both. It knows neither, and does no I/O.
//!
//! The engine owns the run: it decides which step comes next, records every
//! transition and stops for people when a step needs them. A project owns
//! the graph: its steps, their agents and contracts, and the edges between
//! them. An agent owns the work inside one step, and reports how it ended.
//!
//! - [`model`]: the graph a workflow version stores.
//! - [`validate`]: what keeps a graph from being published.
//! - [`predicate`]: the conditions on a condition step's branches.
//! - [`plan`]: the transitions, without IO.
//! - [`entry`]: whether a run can start in the middle of a graph.
//! - [`builtin`]: the workflows that come with Amaru.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod builtin;
pub mod entry;
pub mod model;
pub mod plan;
pub mod predicate;
pub mod validate;
