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
    /// The npm package of the official CLI.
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

/// Every agent CLI.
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
};
