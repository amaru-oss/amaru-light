//! `amaru-runtime`: read the settings, run, and say why it could not.

use amaru_runtime::{
    adapters::log::{self, Level},
    compose,
    settings::Settings,
};
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::{io::Write as _, path::PathBuf, process::ExitCode};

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

async fn run(cli: Cli) -> Result<()> {
    let settings = Settings::load(cli.config.as_deref())?;
    match cli.command {
        None => compose::run(&settings).await,
        Some(Command::SignIn) => {
            let code = compose::sign_in_code(&settings)?;
            Ok(writeln!(std::io::stdout(), "{code}")?)
        }
        Some(Command::Secrets(SecretsCommand::ChangeKey)) => compose::change_key(&settings).await,
        Some(Command::Secrets(SecretsCommand::ForgetAll { .. })) => {
            compose::forget_secrets(&settings).await
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::write(
                Level::Error,
                "failed",
                &[("error", format!("{e:#}").into())],
            );
            ExitCode::FAILURE
        }
    }
}
