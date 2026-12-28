//! The workflows of the projects, as the daemon keeps them in [`records`]. What
//! a graph is and which step comes next is the crate `amaru-workflow`.

pub mod records;

pub use amaru_workflow::{builtin, entry, model, plan, validate};
