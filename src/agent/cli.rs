//! What each driver is made of: the facts of its CLI, which the crate
//! `amaru-agent-cli` holds for Runtime too, and the code that runs it. The
//! daemon asks [`DriverKind::cli`] instead of telling the drivers apart.

use super::{Driver, bob, claude, codex, grok, kimi, omp, opencode};
use crate::settings::DriverKind;
use amaru_agent_cli::Cli;
use serde::Serialize;
use serde_json::Value;

/// Whose sign-in a CLI has, for display only: nothing may decide on access by
/// it. These are the only facts of a sign-in that leave the daemon, and the
/// email is personal data: it stays out of the log, events and prompts, also
/// when an account is named after it (`amaru_support::without_emails`).
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Identity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    /// The subscription, as the provider names it: `team`, `plus`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// Signed in with an API key, which has no person behind it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub api_key: bool,
    /// The last four characters of that key, when it can be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_end: Option<String>,
}

impl Identity {
    /// Signed in with `key`. Nothing is shown of a short key, of which four
    /// characters would tell too much.
    pub fn key(key: Option<&str>) -> Self {
        let chars: Vec<char> = key.unwrap_or_default().trim().chars().collect();
        let end = chars.len().checked_sub(4).filter(|_| chars.len() >= 16);
        Self {
            api_key: true,
            key_end: end.map(|at| chars.iter().skip(at).collect()),
            ..Self::default()
        }
    }
}

/// Looks an environment variable up as the CLI sees it.
pub(super) type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Where a CLI says who is signed in, and how to read it.
#[derive(Debug)]
pub enum IdentitySource {
    /// The JSON that a command prints. The lookup is for an API key that comes
    /// from the environment.
    Command {
        args: &'static [&'static str],
        read: fn(&Value, Lookup<'_>) -> Identity,
    },
    /// A JSON file in the directory of the CLI's [`Instructions`](amaru_agent_cli::Instructions).
    File {
        name: &'static str,
        read: fn(&Value) -> Identity,
    },
}

/// The text at the JSON pointer `path`, unless it is missing or blank.
pub(super) fn text(value: &Value, path: &str) -> Option<String> {
    let text = value.pointer(path)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl DriverKind {
    /// The CLI this driver runs. Ask it instead of matching on the driver.
    pub const fn cli(self) -> &'static Cli {
        match self {
            Self::Claude => &amaru_agent_cli::CLAUDE,
            Self::Codex => &amaru_agent_cli::CODEX,
            Self::Bob => &amaru_agent_cli::BOB,
            Self::OpenCode => &amaru_agent_cli::OPENCODE,
            Self::Omp => &amaru_agent_cli::OMP,
            Self::Kimi => &amaru_agent_cli::KIMI,
            Self::Grok => &amaru_agent_cli::GROK,
        }
    }

    /// Tells who is signed in. None when the CLI does not say.
    pub const fn identity(self) -> Option<&'static IdentitySource> {
        match self {
            Self::Claude => Some(&claude::IDENTITY),
            Self::Codex => Some(&codex::IDENTITY),
            Self::Grok => Some(&grok::IDENTITY),
            // Bob does not say, OpenCode lists the integrations, not whose
            // they are, and omp and Kimi have no command to report the account.
            Self::Bob | Self::OpenCode | Self::Omp | Self::Kimi => None,
        }
    }

    /// A driver for one turn at a time.
    pub(super) fn driver(self) -> Box<dyn Driver> {
        match self {
            Self::Claude => Box::new(claude::Claude),
            Self::Codex => Box::new(codex::Codex),
            Self::Bob => Box::<bob::Bob>::default(),
            Self::OpenCode => Box::new(opencode::OpenCode),
            Self::Omp => Box::new(omp::Omp),
            Self::Kimi => Box::new(kimi::Kimi),
            Self::Grok => Box::new(grok::Grok),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The driver after `kind` in `DriverKind::ALL`. `DriverKind::cli` makes the
    /// compiler ask for a new driver's facts, but not for its place in `ALL`,
    /// which is a plain list. This match has no wildcard, so a new driver does
    /// not compile here either: put it at the end of this chain, and the test
    /// below fails until `ALL` holds it too.
    const fn next(kind: DriverKind) -> Option<DriverKind> {
        match kind {
            DriverKind::Claude => Some(DriverKind::Codex),
            DriverKind::Codex => Some(DriverKind::Bob),
            DriverKind::Bob => Some(DriverKind::OpenCode),
            DriverKind::OpenCode => Some(DriverKind::Omp),
            DriverKind::Omp => Some(DriverKind::Kimi),
            DriverKind::Kimi => Some(DriverKind::Grok),
            DriverKind::Grok => None,
        }
    }

    /// Runtime takes the CLIs from the list, the daemon from the drivers. Every
    /// listed CLI has a driver; omp, Kimi and Grok are the drivers the daemon
    /// has on its own, until the Runtime contract names them.
    #[test]
    fn every_listed_cli_has_a_driver() {
        let drivers: Vec<&str> = DriverKind::ALL.iter().map(|d| d.cli().kind).collect();
        for cli in amaru_agent_cli::ALL {
            assert!(drivers.contains(&cli.kind), "no driver for {}", cli.kind);
        }
        let listed: Vec<&str> = amaru_agent_cli::ALL.iter().map(|c| c.kind).collect();
        let extra: Vec<&str> = drivers
            .into_iter()
            .filter(|k| !listed.contains(k))
            .collect();
        assert_eq!(
            extra,
            [
                amaru_agent_cli::OMP.kind,
                amaru_agent_cli::KIMI.kind,
                amaru_agent_cli::GROK.kind
            ]
        );
    }

    /// The name is the runtime's `driver` in an export and on the page.
    #[test]
    fn every_driver_is_listed_by_its_name_in_settings() {
        let all: Vec<DriverKind> =
            std::iter::successors(Some(DriverKind::Claude), |k| next(*k)).collect();
        assert_eq!(all, DriverKind::ALL);
        for kind in DriverKind::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.cli().name);
        }
    }

    #[test]
    fn a_refusal_says_what_happens_and_not_what_to_do() {
        for driver in DriverKind::ALL {
            for refusal in driver.cli().read_only.unwrap_or_default() {
                crate::testing::assert_indicative(refusal.advice);
            }
        }
    }

    #[test]
    fn says_which_drivers_take_an_effort_or_an_endpoint() {
        let with = |has: fn(&Cli) -> bool| -> Vec<&str> {
            let clis = DriverKind::ALL.iter().map(|d| d.cli());
            clis.filter(|c| has(c)).map(|c| c.name).collect()
        };
        assert_eq!(with(|c| c.reasoning_effort), ["claude", "codex", "grok"]);
        assert_eq!(with(|c| c.endpoint), ["opencode"]);
        let read_only = with(|c| c.read_only.is_some());
        assert_eq!(read_only, ["claude", "codex", "opencode", "grok"]);
        assert_eq!(with(|c| !c.cloud.is_empty()), ["claude"]);
    }
}
