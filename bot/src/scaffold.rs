//! `amaru-bot new`: writes the folder of a new coding bot.

use crate::commands::valid_name;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The base image registry; the tag follows this binary's version.
const BASE_IMAGE: &str = "ghcr.io/amaru-oss/amaru-light";

/// The kind of project a bot works on, which picks its toolchain and checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Kind {
    /// No toolchain and no checks: add your own.
    #[default]
    Bare,
    /// JDK 21 and Maven, checked with `mvn verify`.
    Java,
    /// Rust with rustup, checked with fmt, clippy and test.
    Rust,
    /// Go, checked with gofmt, go vet and go test.
    Go,
}

impl Kind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bare => "bare",
            Self::Java => "java",
            Self::Rust => "rust",
            Self::Go => "go",
        }
    }

    const fn containerfile(self) -> &'static str {
        match self {
            Self::Bare => include_str!("../templates/bare/Containerfile"),
            Self::Java => include_str!("../templates/java/Containerfile"),
            Self::Rust => include_str!("../templates/rust/Containerfile"),
            Self::Go => include_str!("../templates/go/Containerfile"),
        }
    }

    const fn checks(self) -> &'static str {
        match self {
            Self::Bare => include_str!("../templates/bare/checks.yaml"),
            Self::Java => include_str!("../templates/java/checks.yaml"),
            Self::Rust => include_str!("../templates/rust/checks.yaml"),
            Self::Go => include_str!("../templates/go/checks.yaml"),
        }
    }

    const fn toolchain(self) -> &'static str {
        match self {
            Self::Bare => "The image has no toolchain beyond the base image's: add the project's.",
            Self::Java => "The image has JDK 21 and Maven 3.9 from the official Maven image.",
            Self::Rust => "The image has Rust (rustup, with clippy and rustfmt) and a C toolchain.",
            Self::Go => "The image has Go 1.27 from the official Go image, and gcc for cgo.",
        }
    }

    const fn checks_text(self) -> &'static str {
        match self {
            Self::Bare => {
                "None yet: add the commands the project's CI runs to `checks` in\n\
                 `project.yaml`, and install what they need in the `Containerfile`."
            }
            Self::Java => {
                "`mvn -B -ntp verify`. Change the JDK and Maven versions in the\n\
                 `Containerfile` to the ones the project's CI uses."
            }
            Self::Rust => {
                "`cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`\n\
                 and `cargo test --locked`. Set `RUST_TOOLCHAIN` in the `Containerfile` to\n\
                 the release in the project's `rust-toolchain.toml` or CI."
            }
            Self::Go => {
                "`gofmt -l` (no unformatted files), `go vet ./...` and `go test ./...`.\n\
                 Change the Go image tag in the `Containerfile` to the release in the\n\
                 project's `go.mod` or CI."
            }
        }
    }
}

/// What `amaru-bot new` was asked for.
#[derive(clap::Args)]
pub struct NewBot {
    /// The bot's name, which is also its folder's.
    pub name: String,
    /// The kind of project, which picks the toolchain and the checks.
    #[arg(long = "type", value_name = "TYPE", value_enum, default_value_t)]
    pub kind: Kind,
    /// The repository the bot works on (owner/name).
    #[arg(long)]
    pub repo: Option<String>,
    /// The GitHub login of your bot account.
    #[arg(long)]
    pub bot_login: Option<String>,
    /// A login whose feedback on a pull request the bot acts on (repeatable;
    /// default: the repository's owner).
    #[arg(long = "reviewer")]
    pub reviewers: Vec<String>,
    /// The Amaru Light image to build on (default: this version's release,
    /// or early-access for a development build).
    #[arg(long)]
    pub base_image: Option<String>,
    /// Where to create the folder (default: the current directory).
    #[arg(long)]
    pub dir: Option<PathBuf>,
}

/// The base image for this version: a release's own tag, or the rolling
/// early-access build for a development version. Never nightly.
pub fn default_base_image() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let tag = if version.contains('-') {
        "early-access"
    } else {
        version
    };
    format!("{BASE_IMAGE}:{tag}")
}

/// Writes `<dir>/<name>/` and returns its path.
pub fn create(new: &NewBot) -> Result<PathBuf> {
    if !valid_name(&new.name) {
        bail!(
            "'{}' is not a bot name (lowercase letters, digits and dashes)",
            new.name
        );
    }
    let parent = new.dir.clone().unwrap_or_else(|| PathBuf::from("."));
    let folder = parent.join(&new.name);
    if folder.exists() {
        bail!("{} already exists", folder.display());
    }
    let files = render(new)?;
    std::fs::create_dir_all(&folder)
        .with_context(|| format!("cannot create {}", folder.display()))?;
    for (file, text) in files {
        write(&folder.join(file), &text)?;
    }
    Ok(folder)
}

fn write(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
}

/// The files of the bot, by name.
pub fn render(new: &NewBot) -> Result<Vec<(&'static str, String)>> {
    let vars = variables(new)?;
    let fill = |template: &str| fill(template, &vars);
    let project = [
        include_str!("../templates/common/project-head.yaml"),
        new.kind.checks(),
        include_str!("../templates/common/project-tail.yaml"),
    ]
    .concat();
    Ok(vec![
        ("Containerfile", fill(new.kind.containerfile())),
        (
            "amaru.yaml",
            fill(include_str!("../templates/common/amaru.yaml")),
        ),
        (
            "amaru-config.yaml",
            fill(include_str!("../templates/common/amaru-config.yaml")),
        ),
        ("project.yaml", fill(&project)),
        (
            "agent-instructions.md",
            include_str!("../templates/common/agent-instructions.md").to_string(),
        ),
        (
            "README.md",
            fill(include_str!("../templates/common/README.md")),
        ),
    ])
}

fn variables(new: &NewBot) -> Result<Vec<(&'static str, String)>> {
    let repo = new
        .repo
        .clone()
        .unwrap_or_else(|| format!("your-user/{}", new.name));
    let (owner, repo_name) = repo
        .split_once('/')
        .filter(|(o, r)| !o.is_empty() && !r.is_empty() && !r.contains('/'))
        .with_context(|| format!("--repo '{repo}' must be owner/name"))?;
    let bot_login = new.bot_login.as_deref().unwrap_or("your-bot");
    let reviewers = if new.reviewers.is_empty() {
        owner.to_string()
    } else {
        new.reviewers.join(", ")
    };
    let base_image = new.base_image.clone().unwrap_or_else(default_base_image);
    let mut vars = containerfile_parts();
    vars.extend([
        ("fork", format!("{bot_login}/{repo_name}")),
        ("repo", repo.clone()),
        ("name", new.name.clone()),
        ("bot_login", bot_login.to_string()),
        ("reviewers", format!("[{reviewers}]")),
        ("base_image", base_image),
        ("kind", new.kind.name().to_string()),
        ("toolchain", new.kind.toolchain().to_string()),
        ("checks", new.kind.checks_text().to_string()),
    ]);
    Ok(vars)
}

/// The parts every Containerfile shares; they hold other placeholders.
fn containerfile_parts() -> Vec<(&'static str, String)> {
    [
        (
            "containerfile_head",
            include_str!("../templates/common/containerfile-head"),
        ),
        (
            "containerfile_setup",
            include_str!("../templates/common/containerfile-setup"),
        ),
        (
            "containerfile_tail",
            include_str!("../templates/common/containerfile-tail"),
        ),
    ]
    .into_iter()
    .map(|(key, text)| (key, text.trim_end().to_string()))
    .collect()
}

/// Replaces each `{{key}}`, in order: a value may hold later keys.
fn fill(template: &str, vars: &[(&str, String)]) -> String {
    vars.iter()
        .fold(template.to_string(), |text, (key, value)| {
            text.replace(&format!("{{{{{key}}}}}"), value)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_development_version_uses_early_access() {
        let image = default_base_image();
        assert!(image.starts_with("ghcr.io/amaru-oss/amaru-light:"));
        assert!(!image.ends_with(":nightly") && !image.ends_with(":latest"));
    }

    #[test]
    fn every_placeholder_is_filled() {
        for kind in [Kind::Bare, Kind::Java, Kind::Rust, Kind::Go] {
            let new = NewBot {
                name: "demo".into(),
                kind,
                repo: None,
                bot_login: None,
                reviewers: Vec::new(),
                base_image: None,
                dir: None,
            };
            for (file, text) in render(&new).unwrap() {
                assert!(!text.contains("{{"), "{file} of {kind:?}: {text}");
            }
        }
    }
}
