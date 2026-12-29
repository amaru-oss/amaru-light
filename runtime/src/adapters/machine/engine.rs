//! The container engine: is it there, does it run without root, and can it run
//! and limit a container?

use crate::{
    adapters::{programs::find_command, scratch::Scratch},
    domain::{self, Diagnosis, EngineState, Status},
    settings::Engine,
};
use amaru_support::process::{self, Exit, Output, Spec};
use anyhow::Result;
use serde_json::Value;
use std::{path::PathBuf, time::Duration};
use tokio::time::timeout;

const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a page waits to learn what the engine is.
const BRIEF: Duration = Duration::from_secs(5);

/// The most characters of what an engine says that a check repeats.
const MOST: usize = 300;

/// The program that the container is asked to run. It has no files, so an engine
/// that got that far says that it is not there, with the code `NOT_THERE`.
const PROGRAM: &str = "/amaru-check";
/// "The contained command cannot be found", in podman-run(1). When Podman or its
/// runtime fails before that, the code is 125 or 126.
const NOT_THERE: Exit = Exit::Code(127);

/// What was found of the container engine.
pub struct Found {
    pub checks: Vec<Diagnosis>,
    /// Where it keeps its images.
    pub images: Option<PathBuf>,
}

/// An engine that answers.
struct Facts {
    name: &'static str,
    version: String,
    is_rootless: bool,
    /// The limits that it cannot set.
    lacks: Vec<&'static str>,
    images: Option<PathBuf>,
}

const fn names(wanted: Engine) -> &'static [&'static str] {
    match wanted {
        Engine::Auto => &["podman", "docker"],
        Engine::Podman => &["podman"],
        Engine::Docker => &["docker"],
    }
}

/// The first of those wanted that is there.
fn find(wanted: Engine, path: Option<&str>) -> Option<(&'static str, PathBuf)> {
    let find = |name: &&'static str| find_command(name, path).map(|place| (*name, place));
    names(wanted).iter().find_map(find)
}

/// What the engine is, without a try to run a container.
pub async fn ask(wanted: Engine, path: Option<&str>) -> domain::Engine {
    let Some((name, place)) = find(wanted, path) else {
        return domain::Engine {
            state: EngineState::Missing,
            name: None,
            version: String::new(),
        };
    };
    let program = place.to_string_lossy();
    let facts = timeout(BRIEF, facts(name, &program)).await;
    let facts = facts.ok().and_then(Result::ok);
    let can_limit = facts.as_ref().is_some_and(|facts| facts.lacks.is_empty());
    domain::Engine {
        state: if can_limit {
            EngineState::Ready
        } else {
            EngineState::Unsupported
        },
        name: Some(name),
        version: facts.map_or_else(String::new, |facts| facts.version),
    }
}

pub async fn look(wanted: Engine, path: Option<&str>) -> Found {
    let Some((name, place)) = find(wanted, path) else {
        return only(format!(
            "there is no {} on the PATH: install Podman, which also runs without root",
            names(wanted).join(" and no ")
        ));
    };
    let program = place.to_string_lossy().into_owned();
    match facts(name, &program).await {
        Ok(facts) => checks(facts, &program).await,
        Err(why) => only(format!(
            "{name} is there and does not work, so try `{name} info`: {why}"
        )),
    }
}

/// Nothing more can be found out.
fn only(why: String) -> Found {
    Found {
        checks: vec![engine(Status::Failed, why)],
        images: None,
    }
}

fn engine(status: Status, detail: String) -> Diagnosis {
    Diagnosis::new("engine", "Container engine", status, detail)
}

async fn checks(facts: Facts, program: &str) -> Found {
    let version = format!("{} {}", facts.name, facts.version);
    let run = if facts.name == "podman" {
        container(program).await
    } else {
        let why = "not tried: only Podman can start a container without an image";
        (Status::Off, why.to_owned())
    };
    let (status, detail) = run;
    Found {
        checks: vec![
            engine(Status::Ok, version),
            rootless(&facts),
            limits(&facts),
            Diagnosis::new("engine_run", "Running a container", status, detail),
        ],
        images: facts.images,
    }
}

fn rootless(facts: &Facts) -> Diagnosis {
    let (status, detail) = if facts.is_rootless {
        (Status::Ok, "it runs without root".to_owned())
    } else {
        let name = facts.name;
        let why = format!(
            "{name} runs as root, and who breaks out of a container is root too: set up rootless \
             {name} for the user that runs Runtime"
        );
        (Status::Warning, why)
    };
    Diagnosis::new("engine_rootless", "Engine without root", status, detail)
}

fn limits(facts: &Facts) -> Diagnosis {
    let (status, detail) = if facts.lacks.is_empty() {
        let can = "it can limit memory, processors and processes";
        (Status::Ok, can.to_owned())
    } else {
        let lacks = facts.lacks.join(", ");
        let why = format!(
            "it cannot limit these: {lacks}. Let systemd delegate them to the user that runs \
             Runtime (Delegate=cpu memory pids for user@.service), and sign in again"
        );
        (Status::Failed, why)
    };
    Diagnosis::new("engine_limits", "Limits of a container", status, detail)
}

async fn facts(name: &'static str, program: &str) -> Result<Facts, String> {
    let output = run(program, &["info", "--format", "{{json .}}"]).await;
    let (output, text) = output.map_err(|e| short(&format!("{e:#}")))?;
    if !output.success() {
        return Err(short(&output.stderr));
    }
    let all: Value =
        serde_json::from_str(&text).map_err(|e| format!("its answer is no JSON: {e}"))?;
    if name == "podman" {
        Ok(of_podman(&all))
    } else {
        of_docker(&all)
    }
}

fn of_podman(all: &Value) -> Facts {
    let host = &all["host"];
    let controllers = host["cgroupControllers"].as_array();
    let has = |name: &str| controllers.is_some_and(|all| all.iter().any(|one| one == name));
    let needed = [
        ("memory", "memory"),
        ("cpu", "processors"),
        ("pids", "processes"),
    ];
    let lacks = needed
        .into_iter()
        .filter(|(controller, _)| !has(controller));
    Facts {
        name: "podman",
        version: text(&all["version"]["Version"]),
        is_rootless: host["security"]["rootless"] == true,
        lacks: lacks.map(|(_, shown)| shown).collect(),
        images: all["store"]["graphRoot"].as_str().map(PathBuf::from),
    }
}

/// Docker answers also when only its client works, without a version then.
fn of_docker(all: &Value) -> Result<Facts, String> {
    let version = text(&all["ServerVersion"]);
    if version.is_empty() {
        let first = all["ServerErrors"][0].as_str();
        return Err(short(first.unwrap_or("its server does not answer")));
    }
    let options = all["SecurityOptions"].as_array().into_iter().flatten();
    let mut options = options.filter_map(Value::as_str);
    let needed = [
        ("MemoryLimit", "memory"),
        ("CpuCfsQuota", "processors"),
        ("PidsLimit", "processes"),
    ];
    let lacks = needed.into_iter().filter(|(field, _)| all[field] != true);
    Ok(Facts {
        name: "docker",
        version,
        is_rootless: options.any(|option| option.starts_with("name=rootless")),
        lacks: lacks.map(|(_, shown)| shown).collect(),
        images: all["DockerRootDir"].as_str().map(PathBuf::from),
    })
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Start a container with limits. It has an empty folder for its files, so this
/// needs no image and no network.
async fn container(program: &str) -> (Status, String) {
    let said = match empty_and_limited(program).await {
        Ok((output, _)) if output.exit == NOT_THERE => {
            let detail = "a container with limits started".to_owned();
            return (Status::Ok, detail);
        }
        Ok((output, _)) if output.exit == Exit::TimedOut => "it took too long".to_owned(),
        Ok((output, _)) => short(&output.stderr),
        Err(why) => short(&format!("{why:#}")),
    };
    let detail = format!(
        "a container with limits does not start, so no work can run. Try `podman run --rm \
         --memory 64m --pids-limit 16 docker.io/library/busybox true`: {said}"
    );
    (Status::Failed, detail)
}

async fn empty_and_limited(program: &str) -> Result<(Output, String)> {
    let files = Scratch::new()?;
    let place = files.path().to_string_lossy();
    let limits = ["--memory=64m", "--pids-limit=16", "--cpus=0.5"];
    let start = ["run", "--rm", "--network=none"].into_iter().chain(limits);
    let arguments: Vec<&str> = start.chain(["--rootfs", &place, PROGRAM]).collect();
    run(program, &arguments).await
}

async fn run(program: &str, arguments: &[&str]) -> Result<(Output, String)> {
    let spec = Spec {
        program: program.to_owned(),
        args: arguments.iter().map(|one| (*one).to_owned()).collect(),
        cwd: "/".into(),
        timeout: TIMEOUT,
        ..Spec::default()
    };
    let mut said = String::new();
    let output = process::run(&spec, None, &mut |line| said.push_str(line)).await?;
    Ok((output, said))
}

/// The last line of what an engine said, and not all of a long one.
fn short(said: &str) -> String {
    let mut lines = said.lines().map(str::trim);
    let last = lines.rfind(|line| !line.is_empty());
    last.unwrap_or("it did not say why")
        .chars()
        .take(MOST)
        .collect()
}
