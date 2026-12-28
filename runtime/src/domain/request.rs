//! What a caller asks for, and why it is not done.

use std::error::Error;

/// One request to change something. A caller that got no answer sends it again
/// with the same key, and it is done once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// The `operationId` of the contract. Each has its own keys.
    pub operation: &'static str,
    pub key: String,
    /// Of everything the caller asked for.
    pub digest: [u8; 32],
}

/// Why a request was not done. Nothing has changed then.
#[derive(Debug)]
pub enum Refusal {
    NotFound,
    /// The key was used for another request.
    KeyReused,
    /// Another record has what has to be unique.
    Exists(&'static str),
    /// The record is not at the revision that the caller read.
    Changed {
        current: i64,
    },
    /// Nothing the caller did. Only the log says what it was.
    Failed(Box<dyn Error + Send + Sync>),
}

/// Refuse to change a record that is at `current` for a caller that read
/// `expected`.
pub const fn same_revision(expected: i64, current: i64) -> Result<(), Refusal> {
    if expected == current {
        Ok(())
    } else {
        Err(Refusal::Changed { current })
    }
}
