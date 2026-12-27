//! What Runtime keeps between two starts: the folder it lives in and its
//! database.

mod database;
mod error;
mod folder;

pub use database::Database;
pub use error::StoreError;
pub use folder::StateFolder;
