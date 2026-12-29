//! What Runtime keeps between two starts: the folder it lives in and its
//! database, with the secrets sealed in it, the commands it did,
//! the projects, the policy and the workflows, what ran on this machine, the
//! executions, and who may act for the operator.

mod agents;
mod answers;
mod commands;
mod database;
mod error;
mod executions;
mod folder;
mod operations;
mod operators;
mod projects;
mod random;
mod secrets;
mod setup;
mod workflows;

pub use commands::{Begun, Change, Work};
pub use database::{Database, Looked};
pub use error::StoreError;
pub use folder::StateFolder;
pub use operators::{Access, SignInCode};
pub use secrets::Secrets;

fn as_limit(limit: usize) -> Result<i64, crate::domain::Refusal> {
    i64::try_from(limit).map_err(|e| failed(e.into()))
}

fn failed(error: anyhow::Error) -> crate::domain::Refusal {
    crate::domain::Refusal::Failed(error.into())
}
