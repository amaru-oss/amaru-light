//! What is fixed about each agent CLI: its package, how it signs in, where it
//! keeps its files. For the daemon, which adds the code that runs each, and for
//! Runtime. Plain data: this crate does nothing and needs no other.

/// The facts of one agent CLI. The argument lists are defaults, which the
/// runtime's settings can replace; an empty one means that the daemon has no
/// command to run for it.
#[derive(Debug)]
pub struct Cli {
    /// The word that the contract of Runtime has for it.
    pub kind: &'static str,
    /// The usual executable, which is also the driver's name in the settings of
    /// the daemon.
    pub name: &'static str,
    /// Who makes it, for the page.
    pub vendor: &'static str,
    /// The npm package of the official CLI. Empty when a script installs it.
    pub package: &'static str,
    /// What the operator accepts by installing it, shown next to the Install
    /// button when the terms are not plainly open source.
    pub notice: Option<&'static str>,
    /// Signs in.
    pub login: &'static [&'static str],
    /// Signs in with an API key read from stdin.
    pub key_login: &'static [&'static str],
    /// Reports whether it is signed in.
    pub status: &'static [&'static str],
    /// What the status output holds, in lower case, when nobody is signed in
    /// although the command ends well. None when its exit code tells.
    pub signed_out: Option<&'static str>,
    /// An environment variable that signs the CLI in when the status command
    /// still reports signed out. `None` when the status command already tells.
    pub api_key: Option<&'static str>,
    /// Signs out.
    pub logout: &'static [&'static str],
    /// The variable that points it at an account's directory.
    pub account_variable: &'static str,
    /// Variables that it follows before that one, so a program for an account
    /// must not get them.
    pub account_without: &'static [&'static str],
    pub instructions: Instructions,
    /// Whether the driver turns a profile's `reasoning_effort` into a flag.
    /// Without one, an effort that is set has no effect.
    pub reasoning_effort: bool,
    /// Whether the driver takes a runtime's `endpoint`.
    pub endpoint: bool,
    /// Whether the driver can run a read-only turn, and what the CLI says when
    /// it does not start one. `None`: it has no mode Amaru can rely on.
    pub read_only: Option<&'static [Refusal]>,
    /// The environment switches that route this CLI to a cloud back end whose
    /// credentials its own status command cannot vouch for (so readiness must
    /// check them itself). Empty when the CLI has none. Not a `bool`, so adding
    /// it keeps `Cli` within `max-struct-bools`.
    pub cloud: &'static [&'static str],
    /// What installs the CLI from the page.
    pub installer: Installer,
}

/// How a CLI is installed from the page: with npm, or with bun for a
/// CLI whose npm bin runs through bun (oh-my-pi's is a `#!/usr/bin/env bun`
/// script that Node cannot run). [`Script`](Installer::Script) is a CLI that its
/// maker installs with a script of its own. A fact of the CLI, so the install
/// code asks for it instead of matching on the driver; the command lines and
/// prefix of npm and bun live in `amaru-support` (`npm`, `bun`), which this
/// crate does not depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installer {
    Npm,
    Bun,
    /// Lines for `bash -c`.
    Script {
        install: &'static str,
        uninstall: &'static str,
    },
}

/// Where a CLI reads its user-wide instructions.
#[derive(Debug)]
pub struct Instructions {
    /// The variable that moves the directory, when there is one.
    pub variable: Option<&'static str>,
    /// The directory, under the home directory.
    pub dir: &'static str,
    pub file: &'static str,
}

/// Why a CLI did not start a read-only turn, by what it says then.
#[derive(Debug)]
pub struct Refusal {
    /// What it prints to stderr. Not what is in its stream, which the change
    /// under review can have a say in.
    pub says: &'static str,
    /// What an operator can do about it.
    /// Posted on the pull request: in the indicative, see `block_comment` in
    /// `src/lifecycle/mod.rs`.
    pub advice: &'static str,
}

/// Every agent CLI the Runtime contract offers. omp ([`OMP`]), Kimi Code
/// ([`KIMI`]) and Grok Build ([`GROK`]) are daemon-only drivers until the
/// contract names them, so they are not in this list.
pub const ALL: [&Cli; 4] = [&CLAUDE, &CODEX, &BOB, &OPENCODE];

pub const CLAUDE: Cli = Cli {
    kind: "claude_code",
    name: "claude",
    vendor: "Anthropic",
    package: "@anthropic-ai/claude-code",
    notice: Some(
        "Claude Code is Anthropic's software; its use is subject to Anthropic's terms \
         (https://code.claude.com/docs/en/legal-and-compliance).",
    ),
    login: &["auth", "login"],
    // It reads a key from `ANTHROPIC_API_KEY` instead.
    key_login: &[],
    status: &["auth", "status", "--text"],
    signed_out: None,
    api_key: None,
    logout: &["auth", "logout"],
    account_variable: "CLAUDE_CONFIG_DIR",
    account_without: &[],
    instructions: Instructions {
        variable: Some("CLAUDE_CONFIG_DIR"),
        dir: ".claude",
        file: "CLAUDE.md",
    },
    reasoning_effort: true,
    endpoint: false,
    read_only: Some(&[Refusal {
        says: "unknown option '--restricted'",
        advice: "this version of Claude Code has no restricted mode, and an update on the Agents page adds it",
    }]),
    cloud: &["CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_BEDROCK"],
    installer: Installer::Npm,
};

pub const CODEX: Cli = Cli {
    kind: "codex",
    name: "codex",
    vendor: "OpenAI",
    package: "@openai/codex",
    notice: None,
    login: &["login", "--device-auth"],
    key_login: &["login", "--with-api-key"],
    status: &["login", "status"],
    signed_out: None,
    api_key: None,
    logout: &["logout"],
    account_variable: "CODEX_HOME",
    account_without: &[],
    instructions: Instructions {
        variable: Some("CODEX_HOME"),
        dir: ".codex",
        file: "AGENTS.md",
    },
    reasoning_effort: true,
    endpoint: false,
    read_only: Some(&[Refusal {
        says: "bwrap:",
        advice: "Codex cannot start its sandbox here. In a container, Docker needs the option `--security-opt seccomp=unconfined`, and Podman on a machine with SELinux may need `--security-opt label=disable`",
    }]),
    cloud: &[],
    installer: Installer::Npm,
};

pub const BOB: Cli = Cli {
    kind: "bob",
    name: "bob",
    vendor: "IBM",
    package: "@ibm/bob",
    notice: Some(
        "IBM Bob Shell is IBM's program, licensed under IBM's International License \
         Agreement for Non-Warranted Programs. Installing it downloads it for you and \
         accepts that license; do not publish an image that contains it.",
    ),
    // Bob signs in through a browser in its own terminal UI only; its
    // headless runs read `BOB_API_KEY` instead.
    login: &[],
    key_login: &[],
    // Bob has no status command; readiness trusts the install and the
    // failure surfaces on the first turn.
    status: &[],
    signed_out: None,
    api_key: None,
    // Signing out needs an interactive choice.
    logout: &[],
    // Bob keeps everything under its home directory.
    account_variable: "HOME",
    account_without: &[],
    // Bob reads AGENTS.md only from the workspace; every file in
    // ~/.bob/rules is a user-wide rule.
    instructions: Instructions {
        variable: None,
        dir: ".bob/rules",
        file: "amaru.md",
    },
    reasoning_effort: false,
    endpoint: false,
    read_only: None,
    cloud: &[],
    installer: Installer::Npm,
};

pub const OPENCODE: Cli = Cli {
    kind: "opencode",
    name: "opencode",
    vendor: "OpenCode",
    package: "@opencode/cli",
    notice: None,
    // OpenCode v2 requires an integration target and method in
    // non-interactive mode; "opencode" is its own provider and the device
    // flow prints a code/URL and waits, which the web page can show.
    // `--standalone` avoids the shared background service so each account
    // HOME can sign in independently.
    login: &[
        "auth",
        "login",
        "opencode",
        "--method",
        "device",
        "--standalone",
    ],
    // OpenCode stores credentials from its own sign-in flow.
    key_login: &[],
    // Exits 0 even with no credentials: only its output tells.
    status: &["auth", "list", "--standalone"],
    signed_out: Some("no authenticated integrations"),
    api_key: None,
    // Signing out needs an interactive choice of credential.
    logout: &[],
    // Its credentials and config sit under ~/.local and ~/.config.
    account_variable: "HOME",
    account_without: &[
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
    ],
    // OpenCode reads user-wide rules from AGENTS.md in its config
    // directory, which OPENCODE_CONFIG_DIR can move.
    instructions: Instructions {
        variable: Some("OPENCODE_CONFIG_DIR"),
        dir: ".config/opencode",
        file: "AGENTS.md",
    },
    reasoning_effort: false,
    endpoint: true,
    read_only: Some(&[]),
    cloud: &[],
    installer: Installer::Npm,
};

/// oh-my-pi. A daemon-only driver: the Runtime contract has no `omp` kind yet,
/// so this is kept out of [`ALL`] and the daemon reaches it through
/// `DriverKind::cli` instead.
pub const OMP: Cli = Cli {
    kind: "omp",
    name: "omp",
    vendor: "oh-my-pi",
    package: "@oh-my-pi/pi-coding-agent",
    // oh-my-pi is MIT, plainly open source.
    notice: None,
    // omp signs in to a model provider in the terminal, like Codex;
    // `anthropic` matches the default model, and the runtime's `login` can
    // name another provider (such as `openai-codex`).
    login: &["login", "anthropic"],
    // omp reads its API key from `env`, so there is no key sign-in on stdin.
    key_login: &[],
    // No safe exit-code sign-in check: `omp auth export` exits 0 with no
    // credentials; `omp token <provider>` exits non-zero when unauthenticated
    // but prints the credential to stdout (which `login::status` surfaces);
    // and `omp usage` ignores an API key in `env` and calls the network. So
    // readiness trusts the install and a missing sign-in surfaces on the
    // first turn.
    status: &[],
    // No status command, so no signed-out text to read.
    signed_out: None,
    api_key: None,
    // omp has no logout command.
    logout: &[],
    // omp keeps its settings, credentials (agent.db) and sessions under this
    // directory, so an account is one such directory.
    account_variable: "PI_CODING_AGENT_DIR",
    // A named profile takes precedence over `PI_CODING_AGENT_DIR`: omp then
    // reads credentials and sessions from `~/.omp/profiles/<name>/agent`
    // instead, so two accounts would share one sign-in. Withhold the profile
    // variables (omp reads `OMP_PROFILE`, then `PI_PROFILE`); an empty value is
    // the default profile, which leaves `PI_CODING_AGENT_DIR` in charge.
    account_without: &["OMP_PROFILE", "PI_PROFILE"],
    // omp reads user-wide rules from AGENTS.md under its agent directory,
    // which PI_CODING_AGENT_DIR can move (default ~/.omp/agent).
    instructions: Instructions {
        variable: Some("PI_CODING_AGENT_DIR"),
        dir: ".omp/agent",
        file: "AGENTS.md",
    },
    reasoning_effort: false,
    endpoint: false,
    // omp does not advertise read-only review rights yet; it is not offered as
    // a read-only reviewer until that is wired up (follow-up).
    read_only: None,
    // omp has no cloud back end whose credentials readiness must check.
    cloud: &[],
    // omp's npm bin is a `#!/usr/bin/env bun` script, so it installs with bun.
    installer: Installer::Bun,
};

/// Kimi Code. A daemon-only driver like [`OMP`]: the Runtime contract has no
/// `kimi` kind yet, so this is kept out of [`ALL`].
pub const KIMI: Cli = Cli {
    kind: "kimi",
    name: "kimi",
    vendor: "Moonshot AI",
    // Not `kimi-code`: that is someone else's package, which also installs a
    // `kimi`.
    package: "@moonshot-ai/kimi-code",
    // Kimi Code is MIT, plainly open source.
    notice: None,
    // The device flow: it prints a URL and a code, and waits.
    login: &["login"],
    // API keys are part of the providers in its config.toml.
    key_login: &[],
    // No command reports the sign-in, so readiness trusts the install and a
    // missing sign-in surfaces on the first turn.
    status: &[],
    signed_out: None,
    api_key: None,
    // Signing out is a command of its terminal UI only.
    logout: &[],
    // Its configuration, credentials and sessions.
    account_variable: "KIMI_CODE_HOME",
    account_without: &[],
    instructions: Instructions {
        variable: Some("KIMI_CODE_HOME"),
        dir: ".kimi-code",
        file: "AGENTS.md",
    },
    reasoning_effort: false,
    endpoint: false,
    // Its plan mode cannot be combined with print mode, which runs every tool.
    read_only: None,
    cloud: &[],
    installer: Installer::Npm,
};

/// Grok Build. A daemon-only driver like [`OMP`] and [`KIMI`]: the Runtime
/// contract has no `grok` kind yet, so this is kept out of [`ALL`].
pub const GROK: Cli = Cli {
    kind: "grok",
    name: "grok",
    vendor: "SpaceXSI",
    // Not `@xai-official/grok`: npm has only the 1.x CLI, whose `whoami` the
    // driver cannot read. The script installs 2.x.
    package: "",
    notice: Some(
        "Grok Build is SpaceXSI's software; its use is subject to SpaceXSI's terms \
         (https://spacexsi.com/legal/terms-of-service-enterprise).",
    ),
    // The device flow: it prints a URL and a code, and waits.
    login: &["login", "--device-auth"],
    // It reads a key from `XAI_API_KEY` instead.
    key_login: &[],
    // Signed out, it still exits 0 and says so in words.
    status: &["whoami"],
    signed_out: Some("not logged in"),
    // `whoami` reports signed out when only the key is set; the key still
    // signs a turn in.
    api_key: Some("XAI_API_KEY"),
    logout: &["logout"],
    // Its configuration, credentials and sessions.
    account_variable: "GROK_HOME",
    account_without: &[],
    // User-wide rules are every `*.md` in `$GROK_HOME/rules/`.
    instructions: Instructions {
        variable: Some("GROK_HOME"),
        dir: ".grok",
        file: "rules/amaru.md",
    },
    reasoning_effort: true,
    endpoint: false,
    read_only: Some(&[
        Refusal {
            says: "Install bubblewrap",
            advice: "Grok Build needs `bubblewrap` for its sandbox, and it is not installed here",
        },
        Refusal {
            says: "bwrap:",
            advice: "Grok Build cannot start its sandbox here. In a container, Docker needs the option `--security-opt seccomp=unconfined`, and Podman on a machine with SELinux may need `--security-opt label=disable`",
        },
    ]),
    cloud: &[],
    installer: Installer::Script {
        // It puts the CLI in `$GROK_HOME` (`~/.grok`) and links it in
        // `~/.local/bin`. `pipefail` keeps a failed download from passing for
        // an install.
        install: "set -o pipefail; curl -fsSL https://x.ai/cli/unified/install.sh | bash",
        // There is no official way to uninstall. This removes what the script
        // and the CLI unpacked, and only the links that lead there; the
        // settings, sign-in and sessions stay.
        // `cursor-agent` leads there through the `agent-host` next to it, which
        // can be another program's.
        uninstall: "grok=\"${GROK_HOME:-$HOME/.grok}\"; links=\"$HOME/.local/bin\"; \
                    case \"$(readlink \"$links/agent-host\")\" in \"$grok\"/bin/*) \
                    find \"$links\" -type l -lname agent-host -delete ;; esac; \
                    find \"$links\" -type l -lname \"$grok/bin/*\" -delete; \
                    rm -rf \"$grok/bin\" \"$grok/downloads\" \"$grok/runtime\"",
    },
};
