#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The borders of the crate: what its domain and the whole crate may use.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

/// The domain, compiled here without the rest of the crate: a `crate::store`,
/// `crate::adapters` or `super::super::api` in it names nothing, and this
/// test does not compile.
#[allow(dead_code, unused_imports, reason = "it only has to compile")]
#[path = "../src/domain/mod.rs"]
mod domain;

#[test]
fn the_domain_stands_alone() {
    let health = domain::Health {
        phase: domain::Phase::Ok,
        started_at: chrono::DateTime::UNIX_EPOCH,
        uptime: std::time::Duration::ZERO,
    };
    assert_eq!(health.phase, domain::Phase::Ok);
}

/// The crates that the domain may use.
const DOMAIN_MAY_USE: [&str; 2] = ["amaru_workflow", "chrono"];

/// The crates of this package, and the parts of the standard library that
/// reach the world outside of the process.
fn outside() -> Vec<String> {
    let manifest = include_str!("../Cargo.toml");
    let (_, after) = manifest.split_once("[dependencies]").unwrap();
    let (dependencies, _) = after.split_once("\n[").unwrap();
    let crates = dependencies
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .map(|(name, _)| name.replace('-', "_"));
    let std = ["env", "fs", "io", "net", "os", "process", "thread"];
    crates
        .chain(std.iter().map(|part| (*part).to_owned()))
        .chain(["amaru_runtime".to_owned()])
        .filter(|name| !DOMAIN_MAY_USE.contains(&name.as_str()))
        .collect()
}

/// The names of `outside` that `source` has, apart from its comments.
fn used(source: &str, outside: &[String]) -> Vec<String> {
    let code: Vec<&str> = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect();
    let words: BTreeSet<&str> = code
        .iter()
        .flat_map(|line| line.split(|c: char| !c.is_alphanumeric() && c != '_'))
        .collect();
    let found = outside.iter().filter(|name| words.contains(name.as_str()));
    found.cloned().collect()
}

fn sources(folder: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(sources(&path));
        } else {
            let text = fs::read_to_string(&path).unwrap();
            found.push((path.display().to_string(), text));
        }
    }
    found
}

#[test]
fn the_domain_uses_no_io_and_no_framework() {
    let outside = outside();
    assert_eq!(used("use std::{fs, time::Duration};", &outside), ["fs"]);
    assert_eq!(used("fn f() { axum::serve() }", &outside), ["axum"]);
    assert!(used("use chrono::Utc; // no fs", &outside).is_empty());
    let domain = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/domain");
    let files = sources(&domain);
    assert!(files.len() > 1);
    // Its tests may build a graph from JSON.
    let code = files
        .iter()
        .filter(|(file, _)| !file.ends_with("/tests.rs"));
    for (file, text) in code {
        let names = used(text, &outside);
        assert!(names.is_empty(), "{file} uses {names:?}");
    }
}

/// The packages of `Cargo.lock` with what each needs.
fn packages(lock: &str) -> BTreeMap<&str, Vec<&str>> {
    lock.split("[[package]]")
        .skip(1)
        .map(|package| {
            let mut words = package.split('"').skip(1).step_by(2);
            let name = words.next().unwrap();
            let needs = package
                .split_once("dependencies = [")
                .map_or("", |(_, d)| d);
            let needs = needs.split('"').skip(1).step_by(2);
            // `name`, or `name version` when the lock has several.
            (name, needs.filter_map(|n| n.split(' ').next()).collect())
        })
        .collect()
}

/// Runtime shares crates with the daemon, never the daemon's own code: its
/// store and its settings.
#[test]
fn the_crate_does_not_need_the_daemon() {
    let packages = packages(include_str!("../../Cargo.lock"));
    assert!(packages.contains_key("amaru-light"));
    let mut needed = BTreeSet::new();
    let mut open = vec!["amaru-runtime"];
    while let Some(name) = open.pop() {
        if needed.insert(name) {
            open.extend(&packages[name]);
        }
    }
    assert!(needed.contains("axum"), "{needed:?}");
    assert!(!needed.contains("amaru-light"), "{needed:?}");
}
