//! The one place that builds the parts and connects them.

use crate::{
    adapters::{
        log::{self, Level},
        signals::StopSignals,
    },
    api::{self, Api, HealthSource},
    domain::{Health, Phase},
    scheduler::Tasks,
    settings::{Database as Chosen, Settings},
    store::{Database, Secrets, StateFolder},
};
use amaru_contracts::Schemas;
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
    // Before anything can ask for work: a schema this program does not know
    // ends the start. A stop does not wait for it: giving up is safe, as each
    // migration runs in a transaction.
    let database = tokio::select! {
        opened = start_store(settings, &folder) => opened?,
        signal = signals.next() => {
            log::write(Level::Info, "stopping", &[("signal", signal.into())]);
            log::write(Level::Info, "stopped", &[]);
            return Ok(());
        }
    };
    let result = serve_until_stopped(settings, &folder, &database, signals).await;
    database.close().await;
    result?;
    log::write(Level::Info, "stopped", &[]);
    Ok(())
}

/// Open what the store has, also the secrets: a missing key ends the start.
async fn start_store(settings: &Settings, folder: &StateFolder) -> Result<Database> {
    let database = open(settings, folder).await?;
    Secrets::open(&database, &settings.key_file).await?;
    Ok(database)
}

/// Seal every secret with a new key. The state folder has to be free.
pub async fn change_key(settings: &Settings) -> Result<()> {
    let folder = StateFolder::open(&settings.state_dir)?;
    let database = open(settings, &folder).await?;
    let secrets = Secrets::open(&database, &settings.key_file).await?;
    let changed = secrets.change_key().await;
    database.close().await;
    changed.map(|_| log::write(Level::Info, "key_changed", &[]))
}

/// Delete every secret, for when their key is lost.
pub async fn forget_secrets(settings: &Settings) -> Result<()> {
    let folder = StateFolder::open(&settings.state_dir)?;
    let database = open(settings, &folder).await?;
    let deleted = Secrets::forget_all(&database).await;
    database.close().await;
    deleted.map(|n| log::write(Level::Info, "secrets_deleted", &[("count", n.into())]))
}

/// Open the database, and say which one when that fails.
async fn open(settings: &Settings, folder: &StateFolder) -> Result<Database> {
    match &settings.database {
        Chosen::Sqlite => Database::sqlite(folder)
            .await
            .with_context(|| format!("cannot open the database in {}", folder.path().display())),
        Chosen::Postgres(address) => Box::pin(Database::postgres(address))
            .await
            .with_context(|| format!("cannot open the database, {address:?}")),
    }
}

async fn serve_until_stopped(
    settings: &Settings,
    folder: &StateFolder,
    database: &Database,
    mut signals: StopSignals,
) -> Result<()> {
    let phase = watch::Sender::new(Phase::Starting);
    let mut tasks = Tasks::default();
    // Before it says that it started, as it cannot answer without them.
    let schemas = Schemas::new()?;
    let listener = TcpListener::bind(settings.listen)
        .await
        .with_context(|| format!("cannot listen on {}", settings.listen))?;
    let address = listener.local_addr()?;
    tasks.start(serve(listener, schemas, phase.subscribe()));
    phase.send_replace(Phase::Ok);
    log_start(settings, folder, address, database.schema_version().await?);
    let signal = tokio::select! {
        signal = signals.next() => signal,
        error = tasks.failed() => return Err(error),
    };
    log::write(Level::Info, "stopping", &[("signal", signal.into())]);
    phase.send_replace(Phase::Stopping);
    tasks.drain(DRAIN_LIMIT).await
}

fn log_start(settings: &Settings, folder: &StateFolder, address: SocketAddr, schema: i64) {
    let database = match settings.database {
        Chosen::Sqlite => "sqlite",
        Chosen::Postgres(_) => "postgres",
    };
    let fields = [
        ("version", env!("CARGO_PKG_VERSION").into()),
        ("listen", address.to_string().into()),
        ("stateDir", folder.path().display().to_string().into()),
        ("database", database.into()),
        ("schemaVersion", schema.into()),
        ("engine", json!(settings.engine)),
    ];
    log::write(Level::Info, "started", &fields);
}

/// Serve the API until the process stops, and then the requests it has.
async fn serve(
    listener: TcpListener,
    schemas: Schemas,
    phase: watch::Receiver<Phase>,
) -> Result<()> {
    let app = api::router(Api {
        schemas,
        health: health_of(phase.clone()),
        report: Arc::new(|operation, error| {
            let fields = [("operation", operation.into()), ("error", error.into())];
            log::write(Level::Error, "request_failed", &fields);
        }),
    });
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
