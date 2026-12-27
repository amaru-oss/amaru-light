//! What Runtime keeps between two starts: the folder it lives in and its
//! database, and the secrets sealed in it.

mod database;
mod error;
mod folder;
mod secrets;

pub use database::Database;
pub use error::StoreError;
pub use folder::StateFolder;
pub use secrets::{SecretInfo, Secrets};
