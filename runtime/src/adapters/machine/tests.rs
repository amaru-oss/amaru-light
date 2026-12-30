use super::*;
use crate::domain::EngineState;
use std::{fs, os::unix::fs::PermissionsExt as _};
use tempfile::TempDir;

/// A folder with a stand-in for the engine `name`.
fn engine(name: &str, says: &str) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(name);
    fs::write(&file, format!("#!/bin/sh\n{says}\n")).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    folder
}

/// A Podman that runs without root, has the `controllers`, and does `run` to
/// start a container.
fn podman(rootless: bool, controllers: &str, run: &str) -> TempDir {
    let says = format!(
        r#"if [ "$1" = info ]; then
echo '{{"host":{{"cgroupControllers":[{controllers}],"security":{{"rootless":{rootless}}}}},"version":{{"Version":"5.8.1"}},"store":{{"graphRoot":"/"}}}}'
else {run}; fi"#
    );
    engine("podman", &says)
}

const ALL: &str = r#""cpu","io","memory","pids""#;

async fn look(wanted: Engine, folder: &TempDir) -> Vec<Diagnosis> {
    let path = folder.path().to_str().unwrap();
    engine::look(wanted, Some(path)).await.checks
}

/// The one check that failed.
fn failed(all: &[Diagnosis]) -> &Diagnosis {
    let mut failed = all.iter().filter(|one| one.status == Status::Failed);
    let first = failed.next().unwrap();
    assert_eq!(failed.next(), None);
    assert_eq!(first.detail.lines().count(), 1);
    first
}

#[tokio::test]
async fn a_podman_that_can_limit_a_container_is_fine() {
    let run = r#"for one; do last=$one; done
case "$*" in *"--memory=64m --pids-limit=16 --cpus=0.5 --rootfs"*) ;; *) exit 125 ;; esac
test "$last" = /amaru-check && test -d "$(echo "$*" | sed 's/.*--rootfs \([^ ]*\) .*/\1/')" || exit 125
exit 127"#;
    let folder = podman(true, ALL, run);
    let all = look(Engine::Auto, &folder).await;
    assert!(all.iter().all(|one| one.status == Status::Ok), "{all:?}");
    let ids: Vec<&str> = all.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(
        ids,
        ["engine", "engine_rootless", "engine_limits", "engine_run"]
    );
    assert_eq!(all[0].detail, "podman 5.8.1");
}

#[tokio::test]
async fn no_engine_is_one_line() {
    let folder = tempfile::tempdir().unwrap();
    let all = look(Engine::Auto, &folder).await;
    assert_eq!(all.len(), 1);
    assert!(failed(&all).detail.contains("no podman and no docker"));
    // Docker is not taken for the Podman of the settings.
    let folder = engine("docker", "exit 1");
    let all = look(Engine::Podman, &folder).await;
    assert!(failed(&all).detail.contains("install Podman"));
}

#[tokio::test]
async fn an_engine_that_does_not_answer_says_why() {
    let folder = engine(
        "podman",
        "echo first >&2; echo 'no user namespaces' >&2; exit 125",
    );
    let all = look(Engine::Podman, &folder).await;
    let detail = &failed(&all).detail;
    assert!(detail.contains("podman info"), "{detail}");
    assert!(detail.ends_with(": no user namespaces"), "{detail}");
}

#[tokio::test]
async fn an_engine_with_root_is_a_warning() {
    let folder = podman(false, ALL, "exit 127");
    let all = look(Engine::Podman, &folder).await;
    assert_eq!(all[1].id, "engine_rootless");
    assert_eq!(all[1].status, Status::Warning);
    assert!(all[1].detail.contains("rootless podman"));
}

#[tokio::test]
async fn an_engine_that_cannot_limit_names_what() {
    let folder = podman(true, r#""memory""#, "exit 127");
    let all = look(Engine::Podman, &folder).await;
    let found = failed(&all);
    assert_eq!(found.id, "engine_limits");
    assert!(found.detail.contains("processors, processes."), "{found:?}");
    assert!(found.detail.contains("Delegate="));
}

#[tokio::test]
async fn an_engine_that_cannot_run_a_container_says_why() {
    // 126 is what Podman ends with when its runtime fails.
    for code in [0, 125, 126] {
        let run = format!("echo 'crun: no cgroup' >&2; exit {code}");
        let folder = podman(true, ALL, &run);
        let all = look(Engine::Podman, &folder).await;
        let found = failed(&all);
        assert_eq!(found.id, "engine_run", "{code}");
        assert!(found.detail.ends_with(": crun: no cgroup"), "{found:?}");
    }
}

#[tokio::test]
async fn docker_is_asked_in_its_own_words() {
    let says = r#"test "$1" = info || exit 1
echo '{"ServerVersion":"28.1","SecurityOptions":["name=seccomp","name=rootless"],"MemoryLimit":true,"CpuCfsQuota":true,"PidsLimit":false}'"#;
    let folder = engine("docker", says);
    let all = look(Engine::Auto, &folder).await;
    let states: Vec<Status> = all.iter().map(|one| one.status).collect();
    let expected = [Status::Ok, Status::Ok, Status::Failed, Status::Off];
    assert_eq!(states, expected);
    assert!(failed(&all).detail.contains("these: processes."));
    // Its client answers without a server.
    let folder = engine("docker", r#"echo '{"ServerErrors":["no socket"]}'"#);
    let all = look(Engine::Docker, &folder).await;
    assert!(failed(&all).detail.ends_with(": no socket"));
}

#[test]
fn a_state_folder_needs_a_place_to_write() {
    let folder = tempfile::tempdir().unwrap();
    let new = folder.path().join("a/state");
    let found = state_folder(&new);
    assert_eq!(found.status, Status::Ok);
    assert!(found.detail.contains("first start makes"));
    assert!(!new.exists());

    fs::write(folder.path().join("a"), "").unwrap();
    let found = state_folder(&new);
    assert_eq!(found.status, Status::Failed);
    assert!(found.detail.contains("a is not a folder"));

    // Nobody can write there, not even root: `/proc` on Linux, and on macOS,
    // which has no `/proc`, its read-only system volume at `/`.
    let (path, parent) = if cfg!(target_os = "macos") {
        ("/amaru/state", "cannot write in /:")
    } else {
        ("/proc/amaru", "cannot write in /proc")
    };
    let found = state_folder(Path::new(path));
    assert_eq!(found.status, Status::Failed);
    assert!(found.detail.contains(parent), "{found:?}");
}

#[test]
fn a_full_disk_fails_and_a_small_one_warns() {
    let free = |bytes| room(Path::new("/state"), bytes).0;
    assert_eq!(free(Some(LEAST - 1)), Status::Failed);
    assert_eq!(free(Some(LEAST)), Status::Warning);
    assert_eq!(free(Some(ENOUGH)), Status::Ok);
    assert_eq!(free(None), Status::Warning);
    assert!(room(Path::new("/state"), Some(0)).1.contains("free some"));
}

#[tokio::test]
async fn what_is_not_built_yet_is_off() {
    let folder = podman(true, ALL, "exit 127");
    let machine = ThisMachine {
        state_dir: folder.path().to_owned(),
        engine: Engine::Auto,
        path: folder.path().to_str().map(ToOwned::to_owned),
    };
    let all = machine.look().await.unwrap();
    let of = |id: &str| all.iter().find(|one| one.id == id).unwrap().status;
    assert_eq!(of("guard"), Status::Off);
    assert_ne!(of("disk"), Status::Off);
    assert_ne!(of("engine_disk"), Status::Off);
}

#[tokio::test]
async fn an_engine_says_what_it_is_without_a_container() {
    let ask = async |folder: &TempDir| {
        let path = folder.path().to_str().unwrap();
        engine::ask(Engine::Auto, Some(path)).await
    };
    let of = |state, name, version: &str| domain::Engine {
        state,
        name,
        version: version.to_owned(),
    };
    let nothing = ask(&tempfile::tempdir().unwrap()).await;
    assert_eq!(nothing, of(EngineState::Missing, None, ""));
    let ran = tempfile::tempdir().unwrap();
    let run = format!("touch {}/ran", ran.path().display());
    let name = Some("podman");
    let fine = ask(&podman(true, ALL, &run)).await;
    assert_eq!(fine, of(EngineState::Ready, name, "5.8.1"));
    assert!(!ran.path().join("ran").exists());
    let unlimited = ask(&podman(true, "\"cpu\"", &run)).await;
    assert_eq!(unlimited, of(EngineState::Unsupported, name, "5.8.1"));
    let broken = ask(&engine("podman", "exit 1")).await;
    assert_eq!(broken, of(EngineState::Unsupported, name, ""));
    let start = std::time::Instant::now();
    let hangs = ask(&engine("podman", "exec /bin/sleep 25")).await;
    assert_eq!(hangs, of(EngineState::Unsupported, name, ""));
    assert!(start.elapsed().as_secs() < 15);
}
