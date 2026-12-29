//! An empty folder for one program, for as long as it runs.

use anyhow::{Context, Result};
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    env, fs,
    os::unix::fs::DirBuilderExt as _,
    path::{Path, PathBuf},
};

/// It is deleted when this is dropped.
#[derive(Debug)]
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new() -> Result<Self> {
        let mut random = [0; 8];
        let filled = SystemRandom::new().fill(&mut random);
        filled.ok().context("the system gives no random numbers")?;
        let name = format!("amaru-check-{:016x}", u64::from_ne_bytes(random));
        let folder = env::temp_dir().join(name);
        // Fails when it is there: anyone can make something in that place.
        let made = fs::DirBuilder::new().mode(0o700).create(&folder);
        made.with_context(|| format!("cannot make {}", folder.display()))?;
        Ok(Self(folder))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // What is left is small, and the system cleans its folder for such files.
        let _ = fs::remove_dir_all(&self.0);
    }
}
