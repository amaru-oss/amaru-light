//! The manifest of a plugin: what it is, the settings it takes, what it
//! reports, and the addresses and secrets it needs.
//!
//! It is JSON in the plugin file itself, in a custom section named
//! [`SECTION`], so that a plugin is one file and its digest covers both.

use amaru_workflow::{
    model::{Field, FieldType},
    validate::{fields, is_id},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::HashSet;

/// The custom section that holds the manifest.
pub const SECTION: &str = "amaru:manifest";
/// The version of the interface in `wit/` that this daemon runs.
pub const API: u32 = 1;
/// The largest plugin file.
pub const MAX_FILE: usize = 16 * 1024 * 1024;
/// How a WebAssembly component starts: the magic, the version and the layer.
const COMPONENT: [u8; 8] = [0, b'a', b's', b'm', 0x0d, 0, 1, 0];

/// What a plugin says about itself.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The interface it was built for ([`API`]).
    pub api: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// The settings a step gives it.
    #[serde(default)]
    pub config: Vec<Field>,
    /// What it reports.
    #[serde(default)]
    pub outputs: Vec<Field>,
    /// The servers it calls.
    #[serde(default)]
    pub hosts: Vec<Host>,
    #[serde(default)]
    pub secrets: Vec<Secret>,
}

/// A server a plugin calls. The person who installs it approves the address.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Host {
    /// What the plugin's code calls it.
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The address to suggest, as `https://example.com`; empty when each
    /// installation has its own.
    #[serde(default)]
    pub address: String,
}

/// A secret a plugin's requests need. Only requests to its host may carry it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Secret {
    /// What the plugin's code calls it, as `SLACK_TOKEN`.
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The name of the host it is for.
    pub host: String,
    #[serde(default)]
    pub required: bool,
}

/// Whether `text` is an address that a plugin may call: a scheme, a host name
/// and maybe a port, and nothing that a client could read in another way.
pub fn is_address(text: &str) -> bool {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let (host, port) = rest
        .split_once(':')
        .map_or((rest, None), |(h, p)| (h, Some(p)));
    let labels = host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    labels && port.is_none_or(|p| digits(p) && p.parse::<u16>().is_ok_and(|n| n > 0))
}

/// `sha256:<hex>` of a plugin file.
pub fn digest(file: &[u8]) -> String {
    let hash = Sha256::digest(file);
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

impl Manifest {
    /// The manifest in a plugin file. The error names all that is wrong with it.
    pub fn read(file: &[u8]) -> Result<Self> {
        ensure!(
            file.len() <= MAX_FILE,
            "the plugin is larger than {} MB",
            MAX_FILE >> 20
        );
        let found = sections(file)?;
        let [json] = found.as_slice() else {
            bail!(
                "the file needs one {SECTION} section, and has {}",
                found.len()
            );
        };
        let manifest: Self = serde_json::from_slice(json).context("cannot read the manifest")?;
        manifest.check()?;
        Ok(manifest)
    }

    /// Fail with all that is wrong with it.
    pub fn check(&self) -> Result<()> {
        let problems = self.problems();
        ensure!(problems.is_empty(), "{}", problems.join(" "));
        Ok(())
    }

    pub fn host(&self, name: &str) -> Option<&Host> {
        self.hosts.iter().find(|h| h.name == name)
    }

    /// Whether `other` asks for the same hosts and secrets, so that what a
    /// person approved for one goes for the other.
    pub fn asks_the_same(&self, other: &Self) -> bool {
        let hosts =
            |m: &Self| -> HashSet<String> { m.hosts.iter().map(|h| h.name.clone()).collect() };
        let secrets = |m: &Self| -> HashSet<(String, String)> {
            let pair = |s: &Secret| (s.name.clone(), s.host.clone());
            m.secrets.iter().map(pair).collect()
        };
        hosts(self) == hosts(other) && secrets(self) == secrets(other)
    }

    fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.api != API {
            out.push(format!(
                "It is for plugin interface {}, and this Amaru has {API}.",
                self.api
            ));
        }
        let lower = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if !is_id(&self.id) || !self.id.chars().all(lower) {
            out.push("Its id uses lowercase letters, digits and -.".into());
        }
        if self.name.trim().is_empty() {
            out.push("It has no name.".into());
        }
        if !is_version(&self.version) {
            out.push("Its version is not like 1.0.0.".into());
        }
        out.extend(fields(&self.config, "setting"));
        out.extend(fields(&self.outputs, "output"));
        out.extend(self.host_problems());
        out.extend(self.secret_problems());
        out
    }

    fn host_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for h in &self.hosts {
            if !is_id(&h.name) || !seen.insert(&h.name) {
                out.push(format!("The host name {:?} is not allowed.", h.name));
            }
            if !h.address.is_empty() && !is_address(&h.address) {
                out.push(format!("{:?} is not like https://example.com.", h.address));
            }
        }
        out
    }

    fn secret_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for s in &self.secrets {
            if !is_secret_name(&s.name) || !seen.insert(&s.name) {
                out.push(format!("The secret name {:?} is not allowed.", s.name));
            }
            if self.host(&s.host).is_none() {
                out.push(format!("The secret {} is for no host of it.", s.name));
            }
        }
        out
    }

    /// Why `value` is no value for the setting `field`.
    pub fn misfit(field: &Field, value: &str) -> Option<String> {
        let fits = match field.kind {
            FieldType::Text => true,
            FieldType::Number => serde_json::from_str::<f64>(value.trim()).is_ok(),
            FieldType::Boolean => matches!(value.trim(), "true" | "false"),
            FieldType::Choice => field.options.iter().any(|o| o == value),
        };
        let kind = match field.kind {
            FieldType::Text => String::new(),
            FieldType::Number => "a number".to_owned(),
            FieldType::Boolean => "true or false".to_owned(),
            FieldType::Choice => format!("one of {}", field.options.join(", ")),
        };
        (!fits).then(|| format!("The setting {} is not {kind}.", field.name))
    }
}

/// Whether a secret can be called this: a name a variable can have.
fn is_secret_name(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(allowed)
}

fn is_version(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let allowed = |c: char| c.is_ascii_alphanumeric() || ".-+".contains(c);
    version.len() <= 64
        && version.chars().all(allowed)
        && core.split('.').count() == 3
        && core.split('.').all(|n| n.parse::<u32>().is_ok())
}

/// What the manifest sections of a component hold.
fn sections(file: &[u8]) -> Result<Vec<&[u8]>> {
    let mut rest = file
        .strip_prefix(&COMPONENT)
        .context("the file is not a WebAssembly component")?;
    let mut found = Vec::new();
    while let Some((id, after)) = rest.split_first() {
        let (content, next) = sized(after)?;
        rest = next;
        if *id != 0 {
            continue;
        }
        let (name, data) = sized(content)?;
        if name == SECTION.as_bytes() {
            found.push(data);
        }
    }
    Ok(found)
}

/// The bytes that a length in front of them counts, and what follows them.
fn sized(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let mut size = 0usize;
    for (i, byte) in bytes.iter().take(5).enumerate() {
        size |= usize::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return bytes
                .get(i + 1..)
                .and_then(|rest| rest.split_at_checked(size))
                .context("the file is cut short");
        }
    }
    bail!("the file is broken")
}

#[cfg(test)]
mod tests;
