//! Marketplaces: GitHub repositories that offer plugins.
//!
//! Such a repository has an [`INDEX`] on its default branch, which lists its
//! plugin files, each with its digest and a copy of its manifest. The index is
//! only read, never run, and nothing is installed until a person says so. What
//! is installed is the file the person was shown: its digest and its manifest
//! must be the ones in the index.

use crate::forge::Forge;
use amaru_plugin::manifest::{MAX_FILE, Manifest, digest};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// The file of a repository that lists its plugins.
pub const INDEX: &str = "index.json";
/// The marketplace a new installation has.
pub const DEFAULT: &str = "amaru-oss/amaru-plugins";
const MAX_INDEX: u64 = 1024 * 1024;
const MAX_PLUGINS: usize = 500;

/// A plugin that a marketplace offers.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    /// Where its file is in the repository.
    pub file: String,
    pub digest: String,
    pub manifest: Manifest,
}

/// What a marketplace offers, as its index says.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Index {
    pub plugins: Vec<Offer>,
    /// Why some of the listed plugins are left out.
    pub problems: Vec<String>,
}

/// A marketplace someone added, with what Amaru last read of it.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Marketplace {
    pub repo: String,
    /// Whether every installation starts with it.
    pub default: bool,
    #[serde(flatten)]
    pub index: Index,
    /// When the index was read, if it ever was.
    pub read_at: Option<String>,
    /// Why the last try to read it failed. The index is then an older one.
    pub error: Option<String>,
}

impl Offer {
    /// The offer in one entry of an index.
    fn read(entry: Value) -> Result<Self> {
        let offer: Self = serde_json::from_value(entry)?;
        offer.manifest.check()?;
        ensure!(
            is_path(&offer.file),
            "{:?} is no .wasm file in the repository.",
            offer.file
        );
        let hex = offer.digest.strip_prefix("sha256:").unwrap_or_default();
        ensure!(
            hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "Its digest is not like sha256:<64 hex digits>."
        );
        Ok(offer)
    }
}

/// Whether `path` names a plugin file inside of a repository.
fn is_path(path: &str) -> bool {
    path.ends_with(".wasm")
        && !path.chars().any(char::is_control)
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// The plugins that `text`, an index, lists. One that cannot be used does not
/// hide the others.
fn parse(text: &[u8]) -> Result<Index> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Listed {
        plugins: Vec<Value>,
    }
    let listed: Listed = serde_json::from_slice(text)?;
    ensure!(
        listed.plugins.len() <= MAX_PLUGINS,
        "it lists more than {MAX_PLUGINS} plugins"
    );
    let mut index = Index::default();
    let mut seen = HashSet::new();
    for (i, entry) in listed.plugins.into_iter().enumerate() {
        let id = entry["manifest"]["id"].as_str();
        let name = id.map_or_else(|| format!("Plugin {}", i + 1), str::to_owned);
        match Offer::read(entry) {
            Ok(offer) if seen.insert(offer.manifest.id.clone()) => index.plugins.push(offer),
            Ok(_) => index.problems.push(format!("{name}: It is listed twice.")),
            Err(e) => index.problems.push(format!("{name}: {e:#}")),
        }
    }
    Ok(index)
}

/// Read the index of `repo` on GitHub.
pub async fn read(forge: &dyn Forge, repo: &str) -> Result<Index> {
    let Some(text) = forge.file(repo, INDEX, MAX_INDEX).await? else {
        bail!("{repo} has no {INDEX}, or Amaru's GitHub account cannot see the repository");
    };
    parse(&text).with_context(|| format!("cannot read {INDEX} of {repo}"))
}

/// Download the file of `offer`, and check that it is the plugin the index
/// says it is.
pub async fn download(forge: &dyn Forge, repo: &str, offer: &Offer) -> Result<Vec<u8>> {
    let path = &offer.file;
    let Some(file) = forge.file(repo, path, MAX_FILE as u64).await? else {
        bail!("{repo} has no file {path}");
    };
    ensure!(
        digest(&file) == offer.digest,
        "{path} of {repo} is not the file its index lists: the digests differ"
    );
    let manifest = Manifest::read(&file)?;
    ensure!(
        manifest == offer.manifest,
        "{path} of {repo} asks for something else than its index says"
    );
    Ok(file)
}

/// The repository that `text` names: `owner/name`, or its address on the
/// GitHub instance at `web`.
pub fn repository(text: &str, web: &str) -> Result<String> {
    let text = text.trim().trim_end_matches('/');
    let lower = text.to_ascii_lowercase();
    let path = lower
        .strip_prefix(&web.to_ascii_lowercase())
        .and_then(|rest| rest.strip_prefix('/'))
        .map_or(text, |rest| &text[text.len() - rest.len()..]);
    let name = path.strip_suffix(".git").unwrap_or(path);
    ensure!(
        crate::settings::is_repo_name(name),
        "{text:?} is no repository: write owner/name, or its address on {web}"
    );
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests;
