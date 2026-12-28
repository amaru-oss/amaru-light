//! What Runtime is about, without I/O: `tests/boundary.rs` compiles this
//! module on its own.

mod health;
mod operator;
mod request;
mod secret;

pub use health::{Health, Phase};
pub use operator::{Answer, Caller, New, Operators, Record, Session, Token};
pub use request::{Command, Refusal, same_revision};
pub use secret::{KeepsSecrets, SecretInfo, SecretName, SecretValue};
