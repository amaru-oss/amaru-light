//! Whether a program that ended well did what it was for.

use super::find_command;
use crate::domain::Proof;
use amaru_support::{
    process::{self, Exit, Spec},
    terminal::{Then, clean},
};
use anyhow::{Context, Result, bail};
use std::{collections::BTreeMap, time::Duration};

/// How long the command may take that tells who is signed in.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The code of the error when `proof` does not hold.
pub const fn code(proof: &Proof) -> &'static str {
    match proof {
        Proof::Command(_) => "not_on_path",
        Proof::Gone(_) => "still_on_path",
        Proof::SignedIn { .. } => "not_signed_in",
    }
}

/// Find out what is wrong, with the variables that the program had. A stop of
/// the program ends this too.
pub fn after(proof: Proof, variables: BTreeMap<String, String>, without: &[&str]) -> Then {
    let without = without.iter().map(|name| (*name).to_owned()).collect();
    Box::new(move |_| {
        Box::pin(async move {
            match proof {
                Proof::Command(command) => missing(&command, &variables),
                Proof::Gone(command) => left(&command, &variables),
                Proof::SignedIn { line, signed_out } => {
                    let found = is_signed_in(line, signed_out, (variables, without)).await;
                    found.map_or_else(|e| format!("{e:#}"), nobody)
                }
            }
        })
    })
}

fn nobody(signed_in: bool) -> String {
    match signed_in {
        true => String::new(),
        false => "it ended well, and the agent CLI says that nobody is signed in".to_owned(),
    }
}

fn missing(command: &str, variables: &BTreeMap<String, String>) -> String {
    if find_command(command, variables.get("PATH").map(String::as_str)).is_some() {
        return String::new();
    }
    format!(
        "it ended well, and there is no {command} on the PATH: add the folder that it was \
         installed in, or give the agent driver the path as its command"
    )
}

/// npm says nothing when the CLI is not one that it installed.
fn left(command: &str, variables: &BTreeMap<String, String>) -> String {
    let found = find_command(command, variables.get("PATH").map(String::as_str));
    found.map_or_else(String::new, |place| {
        format!(
            "it ended well, and {command} is still there, at {}: remove it the way it was \
             installed",
            place.display()
        )
    })
}

/// Ask the agent CLI. One that does not end by itself did not answer.
pub async fn is_signed_in(
    line: Vec<String>,
    signed_out: Option<&str>,
    (env, without): (BTreeMap<String, String>, Vec<String>),
) -> Result<bool> {
    let mut words = line.into_iter();
    let spec = Spec {
        program: words.next().context("there is no command")?,
        args: words.collect(),
        env,
        without,
        cwd: "/".into(),
        timeout: TIMEOUT,
        lossy: true,
        ..Spec::default()
    };
    let mut said = String::new();
    let mut keep = |line: &str| {
        said.push_str(line);
        said.push('\n');
    };
    let output = process::run(&spec, None, &mut keep)
        .await
        .context("cannot ask the agent CLI whether someone is signed in")?;
    answered(output.exit)?;
    said.push_str(&output.stderr);
    let said = clean(&said).to_lowercase();
    Ok(output.success() && signed_out.is_none_or(|text| !said.contains(text)))
}

fn answered(exit: Exit) -> Result<()> {
    match exit {
        Exit::Code(_) => Ok(()),
        Exit::Signal => bail!("the agent CLI was killed when it was asked who is signed in"),
        _ => bail!(
            "the agent CLI did not say within {} seconds who is signed in",
            TIMEOUT.as_secs()
        ),
    }
}
