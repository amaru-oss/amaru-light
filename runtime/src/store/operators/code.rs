//! The code for one sign-in. The file has only its hash, so whoever makes a
//! code has to show it.

use crate::store::random::{hash, hex, random};
use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta, Utc};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

const FILE: &str = "sign-in-code";
const LIFE: TimeDelta = TimeDelta::minutes(15);
/// 32 characters without those that look like another one.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The place of the code in the state folder. A new code replaces the last one,
/// also while Runtime runs.
#[derive(Clone, Debug)]
pub struct SignInCode(PathBuf);

impl SignInCode {
    /// In the state folder at `folder`.
    pub fn new(folder: &Path) -> Self {
        Self(folder.join(FILE))
    }

    /// Make a code of 100 random bits, and say until when it works.
    pub fn create(&self) -> Result<(String, DateTime<Utc>)> {
        let letters = random::<20>()?.map(|b| char::from(LETTERS[usize::from(b % 32)]));
        let code: String = letters.iter().collect();
        let until = Utc::now() + LIFE;
        self.write(&format!("{}\n{}\n", hex(&hash(&code)), until.to_rfc3339()))
            .with_context(|| format!("cannot write {}", self.0.display()))?;
        let groups: Vec<&str> = [0, 5, 10, 15].iter().map(|i| &code[*i..i + 5]).collect();
        Ok((groups.join("-"), until))
    }

    /// Whole or not at all: Runtime can read it at any moment.
    fn write(&self, text: &str) -> Result<()> {
        let next = self
            .0
            .with_extension(format!("{}.next", std::process::id()));
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&next)?;
        file.write_all(text.as_bytes())?;
        fs::rename(&next, &self.0)?;
        Ok(())
    }

    /// Whether `code` is the one, and use it up. A wrong one changes nothing.
    pub fn take(&self, code: &str) -> Result<bool> {
        let Some(text) = found(fs::read_to_string(&self.0))? else {
            return Ok(false);
        };
        let mut lines = text.lines();
        let expected = lines.next().unwrap_or_default();
        let until = lines.next().and_then(|t| t.parse::<DateTime<Utc>>().ok());
        let code: String = code
            .chars()
            .filter(|c| !matches!(c, ' ' | '-'))
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if until.is_none_or(|until| until <= Utc::now()) || hex(&hash(&code)) != expected {
            return Ok(false);
        }
        // Of two requests with the code, one removes the file.
        Ok(found(fs::remove_file(&self.0))?.is_some())
    }
}

/// `None` for a file that is not there.
fn found<T>(result: std::io::Result<T>) -> Result<Option<T>> {
    match result {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        other => Ok(Some(other.context("cannot use the sign-in code")?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_code_works_once_and_only_its_hash_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let place = SignInCode::new(dir.path());
        assert!(!place.take("").unwrap(), "there is no code yet");
        let (first, _) = place.create().unwrap();
        let (code, until) = place.create().unwrap();
        assert!(until > Utc::now() + TimeDelta::minutes(14));
        let file = dir.path().join(FILE);
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let kept = fs::read_to_string(&file).unwrap();
        assert!(!kept.contains(&code) && !kept.contains(&code.replace('-', "")));

        assert!(!place.take(&first).unwrap(), "a newer code replaced it");
        assert!(place.take(&code.to_lowercase().replace('-', " ")).unwrap());
        assert!(!place.take(&code).unwrap(), "it was used");
    }

    #[test]
    fn a_code_ends() {
        let dir = tempfile::tempdir().unwrap();
        let place = SignInCode::new(dir.path());
        let (code, _) = place.create().unwrap();
        let file = dir.path().join(FILE);
        let kept = fs::read_to_string(&file).unwrap();
        let hash = kept.lines().next().unwrap();
        fs::write(&file, format!("{hash}\n{}\n", Utc::now().to_rfc3339())).unwrap();
        assert!(!place.take(&code).unwrap());
    }
}
