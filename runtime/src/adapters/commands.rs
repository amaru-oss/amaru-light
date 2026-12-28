//! The programs of this machine.

use std::{
    ffi::OsStr,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// Whether `command`, a name or a path, is a program that Runtime can start.
pub fn has_command(command: &str) -> bool {
    in_path(command, std::env::var_os("PATH").as_deref())
}

fn in_path(command: &str, path: Option<&OsStr>) -> bool {
    if command.contains('/') {
        return is_program(Path::new(command));
    }
    let folders = path.map(std::env::split_paths).into_iter().flatten();
    folders
        .map(|folder: PathBuf| folder.join(command))
        .any(|file| is_program(&file))
}

fn is_program(file: &Path) -> bool {
    // One that cannot be read cannot be started either.
    file.metadata()
        .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{Permissions, create_dir, set_permissions, write};

    #[test]
    fn a_program_is_a_file_that_can_run() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        for (name, mode) in [("claude", 0o755), ("notes", 0o644)] {
            write(at(name), "").unwrap();
            set_permissions(at(name), Permissions::from_mode(mode)).unwrap();
        }
        create_dir(at("bin")).unwrap();
        let path = std::env::join_paths([Path::new("/nowhere"), folder.path()]).unwrap();
        for (name, runs) in [
            ("claude", true),
            ("notes", false),
            ("bin", false),
            ("codex", false),
        ] {
            assert_eq!(in_path(name, Some(&path)), runs, "{name}");
            assert_eq!(in_path(at(name).to_str().unwrap(), None), runs, "{name}");
            assert!(!in_path(name, None), "{name}");
        }
    }
}
