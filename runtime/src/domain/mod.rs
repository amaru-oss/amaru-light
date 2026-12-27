//! What Runtime is about, without I/O: `tests/boundary.rs` compiles this
//! module on its own.

mod health;
mod secret;

pub use health::{Health, Phase};
pub use secret::{SecretName, SecretValue};
