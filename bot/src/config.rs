//! The config file: `key = value` lines, read and never sourced, with
//! per-bot overrides (`<bot>.<key>`), and the tokens it names.

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DEFAULT_FIRST_PORT: u16 = 8766;
pub const DEFAULT_BIND: &str = "127.0.0.1";

/// Where amaru-bot keeps its files.
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
}

impl Paths {
    /// `$AMARU_BOT_CONFIG`, else `$XDG_CONFIG_HOME/amaru-bot/config`; and
    /// `$AMARU_BOT_STATE`, else `$XDG_STATE_HOME/amaru-bot`.
    pub fn from_env() -> Result<Self> {
        let home = || -> Result<PathBuf> {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .context("HOME is not set")
        };
        let xdg = |var: &str, fallback: &str| -> Result<PathBuf> {
            match std::env::var_os(var).filter(|v| !v.is_empty()) {
                Some(dir) => Ok(PathBuf::from(dir)),
                None => Ok(home()?.join(fallback)),
            }
        };
        let config = match env("AMARU_BOT_CONFIG") {
            Some(path) => PathBuf::from(path),
            None => xdg("XDG_CONFIG_HOME", ".config")?.join("amaru-bot/config"),
        };
        let state = match env("AMARU_BOT_STATE") {
            Some(path) => PathBuf::from(path),
            None => xdg("XDG_STATE_HOME", ".local/state")?.join("amaru-bot"),
        };
        Ok(Self { config, state })
    }
}

/// A non-empty environment variable.
pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The settings of the config file. A missing file has no settings.
#[derive(Default)]
pub struct Config {
    values: HashMap<String, String>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Self::parse(&text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// The last `key = value` line of each key wins; an empty value unsets
    /// the key. Quotes around a value are removed.
    pub fn parse(text: &str) -> Self {
        let mut values = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = unquote(value.trim());
            if value.is_empty() {
                values.remove(key.trim());
            } else {
                values.insert(key.trim().to_string(), value.to_string());
            }
        }
        Self { values }
    }

    /// The bot's own value (`<bot>.<key>`), else the global one.
    pub fn get(&self, bot: Option<&str>, key: &str) -> Option<&str> {
        bot.and_then(|b| self.values.get(&format!("{b}.{key}")))
            .or_else(|| self.values.get(key))
            .map(String::as_str)
    }
}

fn unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(quote) && value.ends_with(quote) {
            return &value[1..value.len() - 1];
        }
    }
    value
}

/// Warns when others can read the config file, which may hold a token.
pub fn check_mode(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path)
        && meta.permissions().mode() & 0o077 != 0
    {
        eprintln!(
            "amaru-bot: warning: {0} can be read by others; run: chmod 600 '{0}'",
            path.display()
        );
    }
}

/// A secret: from the environment variable `env_var`, else the key `key`,
/// else the output of the command in `<key>_command`. Never printed.
#[expect(
    clippy::disallowed_methods,
    reason = "amaru-bot is a synchronous CLI with no async runtime"
)]
pub fn secret(
    config: &Config,
    bot: Option<&str>,
    env_var: &str,
    key: &str,
) -> Result<Option<String>> {
    if let Some(value) = env(env_var) {
        return Ok(Some(value));
    }
    if let Some(value) = config.get(bot, key) {
        return Ok(Some(value.to_string()));
    }
    let command_key = format!("{key}_command");
    let Some(command) = config.get(bot, &command_key) else {
        return Ok(None);
    };
    let output = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("cannot run {command_key}"))?;
    if !output.status.success() {
        bail!("{command_key} failed");
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first: String = text
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    Ok(Some(first).filter(|t| !t.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_the_shell_script() {
        let config = Config::parse(
            "# comment\n gh_token = \"abc\" \nimage='x/{bot}'\nbind = 1.2.3.4\nbind =\n\
             wanaku.image = local/{bot}:dev\nnot a setting\nfirst_port=1\nfirst_port = 2\n",
        );
        assert_eq!(config.get(None, "gh_token"), Some("abc"));
        assert_eq!(config.get(None, "image"), Some("x/{bot}"));
        assert_eq!(config.get(Some("wanaku"), "image"), Some("local/{bot}:dev"));
        assert_eq!(config.get(Some("camel"), "image"), Some("x/{bot}"));
        assert_eq!(config.get(None, "bind"), None);
        assert_eq!(config.get(None, "first_port"), Some("2"));
    }
}
