//! The folders where the agent CLIs keep the sign-ins of the accounts.

use crate::domain::{Accounts, Refusal};
use anyhow::{Context, Result};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tokio::fs;

/// The end of the name of a mark.
const MARK: &str = ".deleted";

/// One folder for each account that signed in, by its id.
///
/// A mark next to a folder says that someone asked to delete the account. It is
/// there before the account goes and until the folder is gone, so that the next
/// start can delete a folder that is left.
#[derive(Clone, Debug)]
pub struct Folders(PathBuf);

impl Folders {
    /// Those in `place`, which does not need to be there.
    pub const fn new(place: PathBuf) -> Self {
        Self(place)
    }

    /// The folder of `account`, for the owner of Runtime only.
    pub async fn make(&self, account: &str) -> Result<PathBuf> {
        let folder = self.0.join(account);
        let made = fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
            .await;
        made.with_context(|| format!("cannot make {}", folder.display()))?;
        Ok(folder)
    }

    /// The folder of `account`, when it is there.
    pub async fn find(&self, account: &str) -> Result<Option<PathBuf>> {
        let folder = self.0.join(account);
        let is_there = fs::try_exists(&folder).await;
        let is_there = is_there.with_context(|| format!("cannot look at {}", folder.display()))?;
        Ok(is_there.then_some(folder))
    }

    /// Say that `account` is about to be deleted.
    pub async fn mark(&self, account: &str) -> Result<()> {
        if self.find(account).await?.is_some() {
            let mark = self.mark_of(account);
            let marked = fs::write(&mark, "").await;
            marked.with_context(|| format!("cannot write {}", mark.display()))?;
        }
        Ok(())
    }

    /// Delete the folder of `account`, and then its mark.
    pub async fn forget(&self, account: &str) -> Result<()> {
        let folder = self.0.join(account);
        if let Err(why) = gone(&folder, fs::remove_dir_all(&folder).await) {
            // A refused request to delete the same account can have taken it.
            self.mark(account).await?;
            return Err(why);
        }
        self.unmark(account).await
    }

    /// Delete the marked folders whose account is gone. Gives why it could not
    /// delete one.
    pub async fn forget_marked(&self, accounts: &dyn Accounts) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        for account in self.marked().await? {
            let done = match accounts.get(&account).await {
                Err(Refusal::NotFound) => self.forget(&account).await,
                // It was not deleted after all.
                Ok(_) => self.unmark(&account).await,
                Err(other) => Err(anyhow::anyhow!("cannot read {account}: {other:?}")),
            };
            problems.extend(done.err().map(|why| format!("{why:#}")));
        }
        Ok(problems)
    }

    async fn marked(&self) -> Result<Vec<String>> {
        let context = || format!("cannot read {}", self.0.display());
        let mut entries = match fs::read_dir(&self.0).await {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            other => other.with_context(context)?,
        };
        let mut marked = Vec::new();
        while let Some(entry) = entries.next_entry().await.with_context(context)? {
            let name = entry.file_name();
            let account = name.to_str().and_then(|name| name.strip_suffix(MARK));
            marked.extend(account.map(ToOwned::to_owned));
        }
        Ok(marked)
    }

    /// Say that `account` stays.
    pub async fn unmark(&self, account: &str) -> Result<()> {
        let mark = self.mark_of(account);
        gone(&mark, fs::remove_file(&mark).await)
    }

    fn mark_of(&self, account: &str) -> PathBuf {
        self.0.join(format!("{account}{MARK}"))
    }
}

/// Nothing to delete is fine.
fn gone(path: &Path, removed: std::io::Result<()>) -> Result<()> {
    match removed {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(e).with_context(|| format!("cannot delete {}", path.display()))
        }
        _ => Ok(()),
    }
}
