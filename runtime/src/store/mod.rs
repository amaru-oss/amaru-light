//! What Runtime keeps between two starts: the folder it lives in and its
//! database, with the secrets sealed in it and the commands it did.

mod commands;
mod database;
mod error;
mod folder;
mod secrets;

pub use commands::{Begun, Change, Work};
pub use database::Database;
pub use error::StoreError;
pub use folder::StateFolder;
pub use secrets::{SecretInfo, Secrets};
