//! `amaru-runtime`: read the settings, run, and say why it could not.

use amaru_runtime::{
    adapters::log::{self, Level},
    compose,
    settings::Settings,
};
use clap::Parser;
use std::{path::PathBuf, process::ExitCode};

/// Amaru Runtime. A preview: it reports its health and does no work yet.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// The settings file; without one, the defaults
    #[arg(short, long, env = "AMARU_RUNTIME_CONFIG")]
    config: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let run = async { compose::run(&Settings::load(cli.config.as_deref())?).await };
    match run.await {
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
