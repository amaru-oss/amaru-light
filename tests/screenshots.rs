#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods
)]
//! `scripts/screenshots.sh` with a stand-in for podman, which records its
//! arguments and, as the container that copies the screenshots out does,
//! writes into the folder mounted at `/out`.

use std::{os::unix::fs::PermissionsExt, path::Path, process::Command};

const PODMAN: &str = r#"#!/bin/sh
printf '%s\n' "$@" >>"$FAKE_LOG"
for arg in "$@"; do
    case $arg in
        -i) cat >/dev/null ;;
        *:/out:Z) [ -z "$FAKE_PNG" ] || : >"${arg%:/out:Z}/$FAKE_PNG" ;;
    esac
done
"#;

struct Run {
    dir: tempfile::TempDir,
    ok: bool,
    stderr: String,
}

impl Run {
    /// Whether the script passed this argument to podman.
    fn passed(&self, wanted: impl Fn(&str) -> bool) -> bool {
        let log = std::fs::read_to_string(self.dir.path().join("log")).unwrap();
        log.lines().any(wanted)
    }

    fn has_commit(&self) -> bool {
        self.dir.path().join("web/screenshots/COMMIT").exists()
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

/// A repository with a committed `web/` folder, and the stand-in as `podman`.
fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::create_dir(path.join("web")).unwrap();
    std::fs::write(
        path.join("web/package.json"),
        "{\n  \"@playwright/test\": \"1.2.3\"\n}\n",
    )
    .unwrap();
    git(path, &["init", "--quiet"]);
    git(path, &["add", "web/package.json"]);
    git(path, &["commit", "--quiet", "-m", "web"]);
    let podman = path.join("podman");
    std::fs::write(&podman, PODMAN).unwrap();
    std::fs::set_permissions(&podman, std::fs::Permissions::from_mode(0o755)).unwrap();

    dir
}

/// Run the script in a small repository; the containers leave `png`, if any.
fn screenshots(screens: Option<&str>, png: &str) -> Run {
    let dir = repository();
    let path = dir.path();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/screenshots.sh");
    let mut command = Command::new("sh");
    command
        .arg(script)
        .current_dir(path)
        .env("RUNTIME", path.join("podman"))
        .env("FAKE_LOG", path.join("log"))
        .env("FAKE_PNG", png)
        .env_remove("SCREENS");
    if let Some(screens) = screens {
        command.env("SCREENS", screens);
    }
    let out = command.output().unwrap();
    Run {
        dir,
        ok: out.status.success(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[test]
fn takes_every_screen_when_screens_is_unset_or_empty() {
    for screens in [None, Some("")] {
        let run = screenshots(screens, "tickets-light.png");
        assert!(run.ok, "{screens:?}: {}", run.stderr);
        assert!(run.has_commit(), "{screens:?}");
        assert!(!run.passed(|arg| arg.starts_with("SCREENS")), "{screens:?}");
    }
}

#[test]
fn passes_the_named_screens_on() {
    let run = screenshots(Some("cron,settings"), "cron-light.png");
    assert!(run.ok, "{}", run.stderr);
    assert!(run.passed(|arg| arg == "SCREENS=cron,settings"));
}

#[test]
fn fails_when_no_screenshot_was_written() {
    let run = screenshots(None, "");
    assert!(!run.ok);
    assert!(
        run.stderr.contains("no screenshot was written"),
        "{}",
        run.stderr
    );
    // Without it, attach-screenshots refuses to post.
    assert!(!run.has_commit());
}
