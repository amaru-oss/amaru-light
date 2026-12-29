//! `amaru-runtime`: read the settings, run, and say why it could not.

use amaru_runtime::{
    adapters::log::{self, Level},
    compose,
    domain::{Status, is_ready},
    settings::Settings,
};
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::{io::Write as _, path::PathBuf, process::ExitCode, time::Duration};
use tokio::runtime::Runtime;

/// Amaru Runtime. A preview: it reports its health and does no work yet.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// The settings file; without one, the defaults
    #[arg(short, long, env = "AMARU_RUNTIME_CONFIG")]
    config: Option<PathBuf>,
    /// Without a command, Runtime starts
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Print a code to sign in with. It works once, for 15 minutes
    SignIn,
    /// Check what Runtime needs, and say what to do about what is missing.
    /// Runtime changes nothing for this, and can be running
    Doctor,
    /// Look after the stored secrets, while Runtime is stopped
    #[command(subcommand)]
    Secrets(SecretsCommand),
}

#[derive(Subcommand)]
enum SecretsCommand {
    /// Seal every secret with a new key, and delete the old key
    ChangeKey,
    /// Delete every secret, for when the key file is lost
    ForgetAll {
        /// Yes, delete them: there is no way back
        #[arg(long, required = true)]
        yes: bool,
    },
}

/// Ends with an error code when something is missing.
async fn doctor(settings: &Settings) -> Result<ExitCode> {
    let all = compose::doctor(settings).await?;
    let mut out = std::io::stdout();
    for one in &all {
        let mark = match one.status {
            Status::Ok => "ok  ",
            Status::Warning => "warn",
            Status::Failed => "FAIL",
            Status::Off => "off ",
        };
        writeln!(out, "{mark}  {}: {}", one.label, one.detail)?;
    }
    Ok(if is_ready(&all) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

async fn run(cli: Cli) -> Result<ExitCode> {
    let settings = Settings::load(cli.config.as_deref())?;
    match cli.command {
        None => compose::run(&settings).await,
        Some(Command::SignIn) => {
            let code = compose::sign_in_code(&settings)?;
            Ok(writeln!(std::io::stdout(), "{code}")?)
        }
        Some(Command::Doctor) => return doctor(&settings).await,
        Some(Command::Secrets(SecretsCommand::ChangeKey)) => compose::change_key(&settings).await,
        Some(Command::Secrets(SecretsCommand::ForgetAll { .. })) => {
            compose::forget_secrets(&settings).await
        }
    }?;
    Ok(ExitCode::SUCCESS)
}

/// How long to wait at the end for what cannot be cancelled, such as the lookup of a
/// host name. A stop takes at most 9 seconds before this, and `podman stop` kills
/// after 10.
const EXIT_LIMIT: Duration = Duration::from_millis(500);

fn failed(error: &anyhow::Error) -> ExitCode {
    let error = format!("{error:#}").into();
    log::write(Level::Error, "failed", &[("error", error)]);
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => return failed(&e.into()),
    };
    let code = runtime.block_on(run(cli));
    let code = code.unwrap_or_else(|e| failed(&e));
    runtime.shutdown_timeout(EXIT_LIMIT);
    code
}
