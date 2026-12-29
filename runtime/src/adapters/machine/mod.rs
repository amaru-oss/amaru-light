//! The checks of the machine that Runtime runs on.

mod engine;
#[cfg(test)]
mod tests;

use crate::{
    domain::{self, Answer, Diagnosis, Machine, Status},
    settings::Engine,
};
use amaru_support::disk::{human, space};
use nix::unistd::{AccessFlags, access};
use std::path::{Path, PathBuf};

const GIB: u64 = 1 << 30;
/// With less free space than this, work fails.
const LEAST: u64 = GIB;
/// The images and worktrees of a few projects need this much.
const ENOUGH: u64 = 10 * GIB;

/// The machine, as the settings use it.
#[derive(Clone, Debug)]
pub struct ThisMachine {
    pub state_dir: PathBuf,
    pub engine: Engine,
    /// Where the programs are. `None`: the PATH of Runtime.
    pub path: Option<String>,
}

impl Machine for ThisMachine {
    fn look(&self) -> Answer<'_, Vec<Diagnosis>> {
        Box::pin(async move {
            let mut all = vec![
                state_folder(&self.state_dir),
                disk("disk", "Disk of the state folder", &self.state_dir).await,
            ];
            let engine = engine::look(self.engine, self.path.as_deref()).await;
            all.extend(engine.checks);
            if let Some(images) = engine.images {
                all.push(disk("engine_disk", "Disk of the container engine", &images).await);
            }
            let later = [("forge", "Forge access"), ("guard", "Prompt guard")];
            let later = later.map(|(id, label)| {
                Diagnosis::new(id, label, Status::Off, "this version does not use it yet")
            });
            all.extend(later);
            Ok(all)
        })
    }

    fn engine(&self) -> Answer<'_, domain::Engine> {
        Box::pin(async move { Ok(engine::ask(self.engine, self.path.as_deref()).await) })
    }
}

/// Whether Runtime can keep its state in `folder`, or make it.
fn state_folder(folder: &Path) -> Diagnosis {
    let check = |status, detail| Diagnosis::new("state_folder", "State folder", status, detail);
    let there = folder.ancestors().find(|place| place.exists());
    let there = there.unwrap_or(folder);
    if !there.is_dir() {
        let detail = format!(
            "{} is not a folder: set another state_dir, or move that file away",
            there.display()
        );
        return check(Status::Failed, detail);
    }
    let needs = AccessFlags::R_OK | AccessFlags::W_OK | AccessFlags::X_OK;
    if let Err(why) = access(there, needs) {
        let detail = format!(
            "cannot write in {}: {}. Give it to the user that runs Runtime, or set another \
             state_dir",
            there.display(),
            why.desc()
        );
        return check(Status::Failed, detail);
    }
    let detail = folder.display().to_string();
    if there == folder {
        check(Status::Ok, detail)
    } else {
        check(Status::Ok, format!("{detail}, which the first start makes"))
    }
}

async fn disk(id: &str, label: &str, place: &Path) -> Diagnosis {
    let (status, detail) = room(place, space(place).await.map(|(_, free)| free));
    Diagnosis::new(id, label, status, detail)
}

/// What `free` bytes mean for `place`.
fn room(place: &Path, free: Option<u64>) -> (Status, String) {
    let place = place.display();
    let Some(free) = free else {
        let detail = format!("cannot tell how much is free at {place}: look with `df -h`");
        return (Status::Warning, detail);
    };
    let text = format!("{} free at {place}", human(free));
    if free < LEAST {
        (
            Status::Failed,
            format!("{text}: work fails without space, so free some"),
        )
    } else if free < ENOUGH {
        let detail = format!("{text}: images and worktrees need more, so free some soon");
        (Status::Warning, detail)
    } else {
        (Status::Ok, text)
    }
}
