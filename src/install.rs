//! Installing agent CLIs from the web page.
//!
//! Amaru does not ship the agent CLIs: their licenses differ, and some, such
//! as IBM Bob, do not allow redistributing them. The operator installs each
//! one from the page instead, which runs the agent's `install` command line
//! (by default `npm install --global <package>`) as the user that runs the
//! daemon. npm installs into `~/.local` unless a prefix is already set, so
//! the CLI lands in the home directory, on the container's home volume.
//!
//! oh-my-pi is the exception: its npm bin runs through bun, so it installs
//! with `bun install --global` into `~/.bun` (`BUN_INSTALL`) instead, after
//! getting bun itself from npm where it is missing.
//!
//! Grok Build installs with its maker's script, which puts it in `~/.grok`
//! (`GROK_HOME`) and links it in `~/.local/bin`.

use crate::{
    login::{self, LoginView, Logins, Then},
    settings::AgentSettings,
    setup,
};
use amaru_agent_cli::Installer;
use amaru_support::{bun, npm, process, terminal::Terminal};
use anyhow::{Result, bail};
use std::{ffi::OsString, path::PathBuf, process::Stdio, sync::Arc};

/// The environment variable that moves where the installer puts global packages
/// (`NPM_CONFIG_PREFIX` for npm, `BUN_INSTALL` for bun): the one Amaru sets to
/// the default prefix. `None` for a CLI that a script installs.
const fn prefix_var(agent: &AgentSettings) -> Option<&'static str> {
    match agent.driver.cli().installer {
        Installer::Npm => Some(npm::PREFIX_VARIABLE),
        Installer::Bun => Some(bun::PREFIX_VARIABLE),
        Installer::Script { .. } => None,
    }
}

/// Start installing `name`, stopping an install already running for it.
/// Once the install has finished well, the agent's setup runs too (its
/// instructions file and `setup` steps), as at a daemon start, since a CLI
/// that was missing at the start could not be set up then. `base_dir` is
/// where the daemon file is.
pub fn start(
    installs: &Logins,
    instructions: Option<String>,
    name: &str,
    agent: &AgentSettings,
) -> Result<LoginView> {
    let line = agent.install_command();
    let Some((program, args)) = line.split_first() else {
        bail!("installing from the page is turned off for agent {name}");
    };
    let mut cmd = login::program(program, args, &agent.env);
    cmd.stdin(Stdio::null());
    set_prefixes(&mut cmd, agent);
    let then = set_up_after(instructions, name, agent);
    Ok(installs.run_then(name, &mut cmd, Some(then))?.view().into())
}

fn set_up_after(instructions: Option<String>, name: &str, agent: &AgentSettings) -> Then {
    let (name, agent) = (name.to_owned(), agent.clone());
    Box::new(move |login: Arc<Terminal>| {
        Box::pin(async move {
            if instructions.is_none() && agent.setup.is_empty() {
                return String::new();
            }
            login.append(b"\nSetting the agent up\n");
            let failed = setup::prepare_agent(&name, &agent, Ok(instructions), &mut |line| {
                login.append(format!("{line}\n").as_bytes());
            })
            .await;
            match failed {
                0 => "set up".to_owned(),
                n => format!("but {n} setup step(s) failed"),
            }
        })
    })
}

/// The prefix the package manager still needs, by the variables it will have:
/// `~/.local` for npm, `~/.bun` for bun, or `None` when one is already set or
/// there is no home directory.
fn install_prefix(agent: &AgentSettings) -> Option<PathBuf> {
    let var = |name: &str| variable(agent, name);
    match agent.driver.cli().installer {
        Installer::Npm => npm::prefix(var),
        Installer::Bun => bun::prefix(var),
        Installer::Script { .. } => None,
    }
}

/// Give the installer the prefixes it still needs. A CLI that installs with bun
/// gets that of npm too, which installs bun itself.
fn set_prefixes(cmd: &mut tokio::process::Command, agent: &AgentSettings) {
    if let Some(prefix) = install_prefix(agent)
        && let Some(var) = prefix_var(agent)
    {
        cmd.env(var, prefix);
    }
    if agent.driver.cli().installer == Installer::Bun
        && let Some(prefix) = npm::prefix(|name| variable(agent, name))
    {
        cmd.env(npm::PREFIX_VARIABLE, prefix);
    }
}

/// A non-empty variable as the CLI sees it: the agent's `env` first.
fn variable(agent: &AgentSettings, name: &str) -> Option<OsString> {
    agent
        .env
        .get(name)
        .map(OsString::from)
        .or_else(|| std::env::var_os(name))
        .filter(|v| !v.is_empty())
}

/// Whether the agent's `command` can be found: as a path, or on the `PATH`
/// the CLI sees.
pub fn installed(agent: &AgentSettings) -> bool {
    path(agent).is_some()
}

/// Where the agent's `command` is: itself when it is a path, else the first
/// match on the `PATH` the CLI sees.
pub fn path(agent: &AgentSettings) -> Option<PathBuf> {
    process::find(&agent.command, variable(agent, "PATH").as_deref())
}

/// How long `--version` may take.
const VERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The first line `command --version` prints, when the CLI is installed.
pub async fn version(agent: &AgentSettings) -> Option<String> {
    let program = path(agent)?;
    let mut cmd = login::program(
        &program.display().to_string(),
        &["--version".to_owned()],
        &agent.env,
    );
    cmd.stdin(Stdio::null());
    let out = tokio::time::timeout(VERSION_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(120).collect())
}

/// Start uninstalling `name`, stopping an install already running for it.
/// It shares the install's log, so the page shows one at a time.
pub fn uninstall(installs: &Logins, name: &str, agent: &AgentSettings) -> Result<LoginView> {
    let line = agent.uninstall_command();
    let Some((program, args)) = line.split_first() else {
        bail!("uninstalling from the page is turned off for agent {name}");
    };
    let mut cmd = login::program(program, args, &agent.env);
    cmd.stdin(Stdio::null());
    set_prefixes(&mut cmd, agent);
    Ok(installs.run(name, &mut cmd)?.view().into())
}

/// What went wrong with an install, and what to do about it.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct Diagnosis {
    /// `permission`, `network`, `npm_missing`, `bun_missing`, `not_on_path`
    /// or `failed`.
    pub kind: &'static str,
    pub summary: String,
    pub hint: String,
}

/// Read a finished install's log. `None` while it runs or when it went well
/// and the command can be found.
pub fn diagnose(agent: &AgentSettings, view: &LoginView) -> Option<Diagnosis> {
    let exit = view.exit.as_deref()?;
    let found = installed(agent);
    if exit.starts_with("finished") {
        return (!found).then(|| not_on_path(agent));
    }
    Some(classify(agent, &view.output.to_lowercase(), exit))
}

fn classify(agent: &AgentSettings, log: &str, exit: &str) -> Diagnosis {
    let has = |words: &[&str]| words.iter().any(|w| log.contains(w));
    if has(&["eacces", "eperm", "permission denied"]) {
        return denied(agent, log);
    }
    if has(&[
        "enotfound",
        "could not resolve host",
        "failed to connect",
        "etimedout",
        "econnreset",
        "eai_again",
        "network",
    ]) {
        return Diagnosis {
            kind: "network",
            summary: "the installer could not reach the server it downloads from.".to_owned(),
            hint: "Check the network and any proxy settings (HTTPS_PROXY, or the registry for npm and bun), then install again.".to_owned(),
        };
    }
    // What a shell exits with when it does not find a command.
    if agent.driver.cli().installer == Installer::Bun && exit.ends_with(" 127") {
        return no_bun(agent, log);
    }
    Diagnosis {
        kind: "failed",
        summary: format!("The install {exit}."),
        hint: "Read the log above for the first error; run the install command in a terminal as the daemon's user to see more.".to_owned(),
    }
}

/// The shell found no bun: npm put it where the daemon does not look, or there
/// is no npm to get it with.
fn no_bun(agent: &AgentSettings, log: &str) -> Diagnosis {
    if ["bun: not found", "bun: command not found"]
        .iter()
        .any(|words| log.contains(words))
    {
        let bin = npm::prefix(|name| variable(agent, name)).map_or_else(
            || "the bin directory of npm's prefix".to_owned(),
            |prefix| prefix.join("bin").display().to_string(),
        );
        return Diagnosis {
            kind: "not_on_path",
            summary: "npm installed bun, but bun is not on the PATH the daemon uses.".to_owned(),
            hint: format!(
                "Add {bin} to the PATH of the daemon, then install again. The CLI needs bun to run, too."
            ),
        };
    }
    Diagnosis {
        kind: "bun_missing",
        summary: "the installer needs bun, and could not get it with npm.".to_owned(),
        hint: "Install bun (https://bun.sh) for the daemon's user, or npm (Node.js) with its bin directory on the PATH the daemon uses, then install again.".to_owned(),
    }
}

/// The installer could not write: an installation problem, never a sign-in one.
fn denied(agent: &AgentSettings, log: &str) -> Diagnosis {
    // npm gets bun for a CLI that bun installs, so the error can be npm's.
    let (prefix, var) = if log.contains("npm err") {
        (
            npm::prefix(|name| variable(agent, name)),
            Some(npm::PREFIX_VARIABLE),
        )
    } else {
        (install_prefix(agent), prefix_var(agent))
    };
    let prefix = prefix.map_or_else(
        || "the prefix that is set".to_owned(),
        |p| p.display().to_string(),
    );
    let hint = match var {
        Some(var) => format!(
            "Let the user that runs the daemon write to {prefix}, or set {var} in the runtime's env to a directory it owns, then install again."
        ),
        None => "Let the user that runs the daemon write to the directory the log above names, or change the runtime's install command, then install again.".to_owned(),
    };
    Diagnosis {
        kind: "permission",
        summary: "the installer could not write where it installs: this is an installation problem, not a sign-in problem.".to_owned(),
        hint,
    }
}

fn not_on_path(agent: &AgentSettings) -> Diagnosis {
    Diagnosis {
        kind: "not_on_path",
        summary: format!(
            "The install finished, but {} is not on the PATH the daemon gives the CLI.",
            agent.command
        ),
        hint: match install_prefix(agent) {
            Some(prefix) => format!(
                "Add the installer's bin directory ({}/bin) to PATH, or set the runtime's command to the full path.",
                prefix.display()
            ),
            None => format!(
                "Add the directory of {} to PATH, or set the runtime's command to the full path.",
                agent.command
            ),
        },
    }
}

/// When the install command could not even start, such as npm or bun missing.
pub fn diagnose_start(agent: &AgentSettings, error: &anyhow::Error) -> Diagnosis {
    let program = agent.install_command().first().cloned().unwrap_or_default();
    let (kind, tool) = match agent.driver.cli().installer {
        Installer::Npm => ("npm_missing", "npm (Node.js)"),
        Installer::Bun => ("bun_missing", "bun (https://bun.sh)"),
        Installer::Script { .. } => ("failed", "bash"),
    };
    Diagnosis {
        kind,
        summary: format!("{program} could not run: {error:#}."),
        hint: format!(
            "Install {tool} for the daemon's user, or set the runtime's install command with `amaru config apply`."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::DriverKind;
    use std::{collections::BTreeMap, path::Path, time::Duration};

    fn agent(dir: &Path, install: Option<Vec<String>>) -> AgentSettings {
        AgentSettings {
            driver: DriverKind::Bob,
            command: "fake-bob".into(),
            args: vec![],
            model: None,
            reasoning_effort: None,
            env: BTreeMap::from([
                ("HOME".to_owned(), dir.display().to_string()),
                (
                    "PATH".to_owned(),
                    format!("{}:/usr/bin:/bin", dir.join(".local/bin").display()),
                ),
                // Shadow any prefix the daemon's own environment exports
                // (NPM_CONFIG_PREFIX, or BUN_INSTALL where a developer uses
                // bun), so these tests see the home prefix, not the host's.
                ("NPM_CONFIG_PREFIX".to_owned(), String::new()),
                ("npm_config_prefix".to_owned(), String::new()),
                ("BUN_INSTALL".to_owned(), String::new()),
            ]),
            login: None,
            login_with_key: None,
            login_status: None,
            setup: Vec::new(),
            instructions: None,
            install,
            uninstall: None,
            logout: None,
            endpoint: None,
        }
    }

    #[test]
    fn each_driver_installs_its_npm_package() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = agent(dir.path(), None);
        assert_eq!(
            a.install_command().last().map(String::as_str),
            Some("@ibm/bob")
        );
        a.driver = DriverKind::Codex;
        assert_eq!(a.install_command()[..3], ["npm", "install", "--global"]);
        assert_eq!(
            a.install_command().last().map(String::as_str),
            Some("@openai/codex")
        );
        a.driver = DriverKind::Claude;
        assert_eq!(
            a.install_command().last().map(String::as_str),
            Some("@anthropic-ai/claude-code")
        );
        a.driver = DriverKind::OpenCode;
        assert_eq!(
            a.install_command().last().map(String::as_str),
            Some("@opencode/cli")
        );
        assert_eq!(a.driver.cli().notice, None);
        assert!(DriverKind::Bob.cli().notice.unwrap().contains("license"));
    }

    /// Grok Build installs with its maker's script, which has no prefix to set.
    #[test]
    fn grok_installs_with_the_official_script() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = agent(dir.path(), None);
        a.driver = DriverKind::Grok;
        let install = a.install_command();
        assert_eq!(install[..2], ["bash", "-c"]);
        assert!(install[2].contains("https://x.ai/cli/unified/install.sh"));
        assert_eq!(install_prefix(&a), None);
        assert!(!denied(&a, "").hint.contains("set  in"));
        assert!(
            denied(&a, "")
                .hint
                .contains("directory the log above names")
        );
        assert!(!denied(&a, "").hint.contains("prefix that is set"));
        let offline = view("curl: (6) Could not resolve host: x.ai", "failed");
        assert_eq!(diagnose(&a, &offline).unwrap().kind, "network");
    }

    /// Uninstalling Grok removes what its script made, and nothing else: not
    /// the sign-in, and not another program's link.
    #[tokio::test]
    async fn uninstalling_grok_keeps_the_sign_in_and_other_programs() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let (grok, bin) = (dir.path().join(".grok"), dir.path().join(".local/bin"));
        for folder in [&bin, &grok.join("bin"), &grok.join("downloads")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(grok.join("auth.json"), "{}").unwrap();
        symlink(grok.join("bin/grok"), bin.join("grok")).unwrap();
        symlink(grok.join("bin/agent-host"), bin.join("agent-host")).unwrap();
        symlink("agent-host", bin.join("cursor-agent")).unwrap();
        symlink("/opt/other/agent", bin.join("agent")).unwrap();
        let mut a = agent(dir.path(), None);
        a.driver = DriverKind::Grok;
        a.env.insert("GROK_HOME".into(), String::new());
        uninstalled(&a).await;
        let left = |name: &str| bin.join(name).is_symlink();
        assert!(!left("grok") && !left("agent-host") && !left("cursor-agent"));
        assert!(left("agent"));
        assert!(!grok.join("bin").exists() && !grok.join("downloads").exists());
        assert!(grok.join("auth.json").exists());

        // An `agent-host` of another program keeps the links that lead to it.
        symlink("/opt/other/agent-host", bin.join("agent-host")).unwrap();
        symlink("agent-host", bin.join("cursor-agent")).unwrap();
        uninstalled(&a).await;
        assert!(left("agent-host") && left("cursor-agent"));
    }

    /// Uninstall the CLI of `a`, and wait until that has gone well.
    async fn uninstalled(a: &AgentSettings) {
        let installs = Logins::default();
        uninstall(&installs, "cli", a).unwrap();
        for _ in 0..100 {
            if !installs.get("cli").unwrap().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let exit = installs.get("cli").unwrap().exit;
        assert_eq!(exit.as_deref(), Some("finished"));
    }

    /// oh-my-pi installs with bun, not npm, into `~/.bun` (`BUN_INSTALL`).
    #[test]
    fn omp_installs_with_bun() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = agent(dir.path(), None);
        a.driver = DriverKind::Omp;
        let line = a.install_command().join(" ");
        assert!(line.ends_with("bun install --global @oh-my-pi/pi-coding-agent"));
        assert_eq!(a.uninstall_command()[..3], ["bun", "remove", "--global"]);
        assert_eq!(a.driver.cli().notice, None);
        assert_eq!(install_prefix(&a), Some(dir.path().join(".bun")));
        a.env.insert("BUN_INSTALL".into(), "/opt/bun".into());
        assert_eq!(install_prefix(&a), None);
        let missing = view("sh: 1: npm: not found", "failed with exit code 127");
        let missing = diagnose(&a, &missing).unwrap();
        assert_eq!(missing.kind, "bun_missing");
        assert!(missing.hint.contains("https://bun.sh"));
        let hidden = view("sh: 1: bun: not found", "failed with exit code 127");
        let hidden = diagnose(&a, &hidden).unwrap();
        assert_eq!(hidden.kind, "not_on_path");
        assert!(hidden.hint.contains(".local/bin"));
        assert!(denied(&a, "").hint.contains("BUN_INSTALL"));
        let of_npm = denied(&a, "npm error code eacces").hint;
        assert!(of_npm.contains("NPM_CONFIG_PREFIX") && of_npm.contains(".local"));
    }

    /// bun itself goes where npm puts the other CLIs.
    #[tokio::test]
    async fn omp_gets_the_prefixes_of_bun_and_of_npm() {
        let dir = tempfile::tempdir().unwrap();
        let show = "echo \"bun=$BUN_INSTALL npm=$NPM_CONFIG_PREFIX\"";
        let line = vec!["sh".into(), "-c".into(), show.into()];
        let mut a = agent(dir.path(), Some(line));
        a.driver = DriverKind::Omp;
        let installs = Logins::default();
        start(&installs, None, "omp", &a).unwrap();
        for _ in 0..100 {
            if !installs.get("omp").unwrap().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let home = dir.path().display();
        let output = installs.get("omp").unwrap().output;
        let want = format!("bun={home}/.bun npm={home}/.local");
        assert!(output.contains(&want), "{output}");
    }

    #[tokio::test]
    async fn installs_into_the_home_prefix_and_then_finds_the_command() {
        let dir = tempfile::tempdir().unwrap();
        // A stand-in for npm: put an executable in "$NPM_CONFIG_PREFIX/bin".
        let script = r#"mkdir -p "$NPM_CONFIG_PREFIX/bin" && printf '#!/bin/sh\n' > "$NPM_CONFIG_PREFIX/bin/fake-bob" && chmod +x "$NPM_CONFIG_PREFIX/bin/fake-bob" && echo installed"#;
        let mut a = agent(
            dir.path(),
            Some(vec!["sh".into(), "-c".into(), script.into()]),
        );
        // The setup step runs the freshly installed command.
        a.setup = vec![vec![]];
        assert!(!installed(&a));
        let installs = Logins::default();
        start(&installs, None, "bob", &a).unwrap();
        let mut view = installs.get("bob").unwrap();
        for _ in 0..100 {
            if !view.running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            view = installs.get("bob").unwrap();
        }
        assert_eq!(view.exit.as_deref(), Some("finished, set up"));
        assert!(view.output.contains("setup bob: ok"));
        assert!(view.output.contains("installed"));
        assert!(installed(&a));
    }

    #[test]
    fn an_empty_install_turns_the_button_off_and_a_set_prefix_wins() {
        let dir = tempfile::tempdir().unwrap();
        let off = agent(dir.path(), Some(vec![]));
        assert!(start(&Logins::default(), None, "bob", &off).is_err());
        let mut a = agent(dir.path(), None);
        assert_eq!(install_prefix(&a), Some(dir.path().join(".local")));
        a.env.insert("NPM_CONFIG_PREFIX".into(), "/opt/npm".into());
        assert_eq!(install_prefix(&a), None);
    }

    fn view(output: &str, exit: &str) -> LoginView {
        LoginView {
            running: false,
            output: output.into(),
            exit: Some(exit.into()),
            started_at: String::new(),
        }
    }

    #[test]
    fn tells_install_problems_apart_from_sign_in_problems() {
        let dir = tempfile::tempdir().unwrap();
        let a = agent(dir.path(), None);
        let denied = view(
            "npm ERR! code EACCES\nnpm ERR! permission denied, mkdir '/usr/lib/node_modules'",
            "failed with exit code 243",
        );
        let d = diagnose(&a, &denied).unwrap();
        assert_eq!(d.kind, "permission");
        assert!(d.summary.contains("not a sign-in problem"));
        assert!(d.hint.contains(".local"));
        let offline = view("npm ERR! code ENOTFOUND", "failed with exit code 1");
        assert_eq!(diagnose(&a, &offline).unwrap().kind, "network");
        let other = view("boom", "failed with exit code 2");
        assert_eq!(diagnose(&a, &other).unwrap().kind, "failed");
        // Finished, but the command is not on the PATH.
        assert_eq!(
            diagnose(&a, &view("", "finished")).unwrap().kind,
            "not_on_path"
        );
        let running = LoginView {
            running: true,
            exit: None,
            ..view("", "")
        };
        assert!(diagnose(&a, &running).is_none());
        let missing = diagnose_start(&a, &anyhow::anyhow!("No such file"));
        assert_eq!(missing.kind, "npm_missing");
    }

    /// The version, retried: a script just written can be "busy" while
    /// another test forks.
    async fn settled_version(a: &AgentSettings) -> Option<String> {
        for _ in 0..20 {
            if let Some(v) = version(a).await {
                return Some(v);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        None
    }

    #[tokio::test]
    async fn finds_the_path_and_version_and_uninstalls() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let cli = bin.join("fake-bob");
        std::fs::write(&cli, "#!/bin/sh\necho 'fake-bob 1.2.3'\n").unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&cli, mode).unwrap();
        let mut a = agent(dir.path(), None);
        assert_eq!(path(&a), Some(cli.clone()));
        assert_eq!(settled_version(&a).await.as_deref(), Some("fake-bob 1.2.3"));
        assert_eq!(a.uninstall_command()[..3], ["npm", "uninstall", "--global"]);
        let removal = format!("rm {}", cli.display());
        a.uninstall = Some(vec!["sh".into(), "-c".into(), removal]);
        let installs = Logins::default();
        uninstall(&installs, "bob", &a).unwrap();
        for _ in 0..100 {
            if !installs.get("bob").unwrap().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!installed(&a));
        assert_eq!(version(&a).await, None);
        a.uninstall = Some(vec![]);
        assert!(uninstall(&installs, "bob", &a).is_err());
    }
}
