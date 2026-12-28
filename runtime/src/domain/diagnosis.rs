//! What Runtime needs around it, and what of that is missing.

use super::Answer;

/// How a check came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// Works, and needs a look.
    Warning,
    /// Runtime cannot do its work until it is fixed.
    Failed,
    /// Not in use, or not looked at.
    Off,
}

/// One thing that Runtime needs. A person can pass its text on, so it never has
/// a secret or an email address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnosis {
    /// Always the same one for the same thing: lowercase letters, digits, `_`.
    pub id: String,
    pub label: String,
    pub status: Status,
    /// One line. When something is wrong, it says what to do.
    pub detail: String,
}

impl Diagnosis {
    pub fn new(id: &str, label: &str, status: Status, detail: impl Into<String>) -> Self {
        Self {
            id: id.to_owned(),
            label: label.to_owned(),
            status,
            detail: detail.into(),
        }
    }
}

/// Whether nothing failed.
pub fn is_ready(all: &[Diagnosis]) -> bool {
    all.iter().all(|one| one.status != Status::Failed)
}

/// The machine that Runtime runs on.
pub trait Machine: Send + Sync {
    /// Look at everything that Runtime needs of it.
    fn look(&self) -> Answer<'_, Vec<Diagnosis>>;
}
