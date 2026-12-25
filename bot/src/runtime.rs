//! The container runtime: Podman or Docker, driven through its command line.

use anyhow::{Context, Result, bail};
use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};

/// The label every container amaru-bot starts carries, with the bot's name.
pub const BOT_LABEL: &str = "amaru-bot.bot";
/// The label with the bot's host port.
pub const PORT_LABEL: &str = "amaru-bot.port";
/// Container and volume names are this prefix and the bot's name.
pub const PREFIX: &str = "amaru-light-";

/// A container of a bot, as the runtime describes it.
pub struct Container {
    /// running, exited, ...
    pub state: String,
    /// The host port, from its label; `None` when amaru-bot did not start it.
    pub port: Option<u16>,
    pub image: String,
}

#[derive(Clone)]
pub struct Runtime {
    program: String,
}

impl Runtime {
    /// The configured runtime, which must be installed; without one, Podman
    /// when it is installed, else Docker.
    pub fn resolve(configured: Option<&str>) -> Result<Self> {
        if let Some(program) = configured {
            if !installed(program) {
                bail!("'{program}' is not installed (set runtime in the config file)");
            }
            return Ok(Self::new(program));
        }
        ["podman", "docker"]
            .into_iter()
            .find(|p| installed(p))
            .map(Self::new)
            .context("neither podman nor docker is installed (set runtime in the config file)")
    }

    fn new(program: &str) -> Self {
        Self {
            program: program.to_string(),
        }
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    /// Whether this is Podman, which needs `:U` on volumes to give them to
    /// the container's user.
    pub fn is_podman(&self) -> bool {
        Path::new(&self.program)
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| name.starts_with("podman"))
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "amaru-bot is a synchronous CLI with no async runtime"
    )]
    pub fn command(&self) -> Command {
        Command::new(&self.program)
    }

    /// The trimmed output of a runtime command, or `None` when it fails.
    pub fn output<I, S>(&self, args: I) -> Option<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let output = self
            .command()
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Runs a runtime command with its output hidden; fails with `what`.
    pub fn quiet<I, S>(&self, args: I, what: &str) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let status = self
            .command()
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .with_context(|| format!("cannot run {}", self.program))?;
        if !status.success() {
            bail!("{what}");
        }
        Ok(())
    }

    /// A Go template of `container inspect`, or `None` without the container.
    pub fn inspect(&self, name: &str, format: &str) -> Option<String> {
        self.output(["container", "inspect", "--format", format, name])
    }

    /// The container's state (running, exited, ...), or `None`.
    pub fn state(&self, name: &str) -> Option<String> {
        self.inspect(name, "{{.State.Status}}")
            .filter(|s| !s.is_empty())
    }

    pub fn label(&self, name: &str, label: &str) -> Option<String> {
        self.inspect(name, &format!("{{{{index .Config.Labels \"{label}\"}}}}"))
            .filter(|l| !l.is_empty() && l != "<no value>")
    }

    /// The HOME an image sets, or `None` when the image is not there.
    pub fn image_home(&self, image: &str) -> Option<String> {
        let env = self.output([
            "image",
            "inspect",
            "--format",
            "{{range .Config.Env}}{{println .}}{{end}}",
            image,
        ])?;
        env.lines()
            .find_map(|l| l.strip_prefix("HOME="))
            .map(str::to_string)
    }

    /// What the list shows of a container, read in one call so that a
    /// container that goes away meanwhile is not half there. `None`
    /// without the container.
    pub fn container(&self, name: &str) -> Option<Container> {
        let format = format!(
            "{{{{.State.Status}}}}|{{{{index .Config.Labels \"{PORT_LABEL}\"}}}}|{{{{.Config.Image}}}}"
        );
        let text = self.inspect(name, &format)?;
        let mut fields = text.splitn(3, '|');
        Some(Container {
            state: fields.next()?.to_string(),
            port: fields.next()?.parse().ok(),
            image: fields.next()?.to_string(),
        })
    }

    /// The bots with a container, running ones only unless `all`. Fails when
    /// the runtime does, rather than report that there are none.
    pub fn bots(&self, all: bool) -> Result<Vec<String>> {
        let filter = format!("label={BOT_LABEL}");
        let mut args = vec!["ps", "--filter", &filter, "--format", "{{.Names}}"];
        if all {
            args.insert(1, "-a");
        }
        let output = self
            .command()
            .args(args)
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("cannot run {}", self.program))?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            bail!(
                "{} cannot list its containers: {}",
                self.program,
                error.trim()
            );
        }
        let mut bots: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|n| n.trim().strip_prefix(PREFIX).map(str::to_string))
            .collect();
        bots.sort();
        bots.dedup();
        Ok(bots)
    }
}

/// Whether `program` can be run: a path to a file, or a name on `PATH`.
fn installed(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}
