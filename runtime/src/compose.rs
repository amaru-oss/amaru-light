//! The one place that builds the parts and connects them.

use crate::{
    adapters::{
        log::{self, Level},
        signals::StopSignals,
    },
    api::{self, HealthSource},
    domain::{Health, Phase},
    scheduler::Tasks,
    settings::Settings,
    store::StateFolder,
};
use anyhow::{Context, Result};
use serde_json::json;
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::watch};

/// How long running requests and tasks may take to finish after a stop
/// signal: less than the 10 seconds that `podman stop` waits before it kills.
const DRAIN_LIMIT: Duration = Duration::from_secs(8);

/// Run until a signal says to stop, then finish what is running.
pub async fn run(settings: &Settings) -> Result<()> {
    // First, so that a signal during the start is not lost.
    let mut signals = StopSignals::listen()?;
    // Held until everything below has ended.
    let folder = StateFolder::open(&settings.state_dir)?;
    let phase = watch::Sender::new(Phase::Starting);
    let mut tasks = Tasks::default();
    let listener = TcpListener::bind(settings.listen)
        .await
        .with_context(|| format!("cannot listen on {}", settings.listen))?;
    let address = listener.local_addr()?;
    tasks.start(serve(listener, phase.subscribe()));
    phase.send_replace(Phase::Ok);
    log_start(settings, &folder, address);
    let signal = tokio::select! {
        signal = signals.next() => signal,
        error = tasks.failed() => return Err(error),
    };
    log::write(Level::Info, "stopping", &[("signal", signal.into())]);
    phase.send_replace(Phase::Stopping);
    tasks.drain(DRAIN_LIMIT).await?;
    log::write(Level::Info, "stopped", &[]);
    Ok(())
}

fn log_start(settings: &Settings, folder: &StateFolder, address: SocketAddr) {
    let fields = [
        ("version", env!("CARGO_PKG_VERSION").into()),
        ("listen", address.to_string().into()),
        ("stateDir", folder.path().display().to_string().into()),
        ("database", json!(settings.database)),
        ("engine", json!(settings.engine)),
    ];
    log::write(Level::Info, "started", &fields);
}

/// Serve the API until the process stops, and then the requests it has.
async fn serve(listener: TcpListener, phase: watch::Receiver<Phase>) -> Result<()> {
    let app = api::router(health_of(phase.clone()));
    axum::serve(listener, app)
        .with_graceful_shutdown(stopping(phase))
        .await
        .context("the HTTP server failed")
}

/// The health of a process that starts now.
fn health_of(phase: watch::Receiver<Phase>) -> HealthSource {
    let (started_at, clock) = (chrono::Utc::now(), Instant::now());
    Arc::new(move || Health {
        phase: *phase.borrow(),
        started_at,
        uptime: clock.elapsed(),
    })
}

/// Wait until the process stops, or is gone.
async fn stopping(mut phase: watch::Receiver<Phase>) {
    let _ = phase.wait_for(|now| *now == Phase::Stopping).await;
}
