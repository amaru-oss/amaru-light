//! What the daemon and the process that runs a plugin tell each other: one
//! JSON value per line.
//!
//! The daemon starts with an [`Order`] and the bytes of the plugin file. The
//! process loads it, says [`Said::Ready`], and runs it when the order has an
//! input. The plugin then asks ([`Said::Fetch`], which gets an [`Answer`]) or
//! tells ([`Said::Log`]), until the process says [`Said::Ended`] or
//! [`Said::Broke`].

use serde::{Deserialize, Serialize};

/// The first line to the process; the plugin file follows it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Order {
    /// How many bytes the plugin file has.
    pub size: usize,
    /// What to run it with; none only checks that it could run.
    pub input: Option<Input>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub ticket: Ticket,
    /// The settings, as a JSON object.
    pub config: String,
}

/// The ticket a step runs for.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub repo: String,
    pub number: String,
    pub title: String,
    pub url: String,
    pub pull_request: Option<String>,
}

/// A line from the process.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Said {
    Log(String),
    Fetch(Fetch),
    /// The plugin is loaded, and runs now if it has an input.
    Ready,
    Ended(Ended),
    /// The plugin cannot run, or stopped in the middle, and why.
    Broke(String),
}

/// A request a plugin asks for.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Fetch {
    pub host: String,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// What came of a request, or why there is no answer.
pub type Answer = Result<Response, String>;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// How a plugin says its step ended.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Ended {
    /// Its outputs, as a JSON object.
    Completed(String),
    Failed(String),
    Blocked(String),
}
