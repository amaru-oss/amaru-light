//! The one place that builds the parts and connects them.

use crate::{
    adapters::{
        forge::Forges,
        log::{self, Level},
        machine::ThisMachine,
        programs::{FindSecret, Folders, Programs, cut_off, has_command},
        signals::StopSignals,
    },
    api::{self, Api, Changes, Checked, HealthSource, Tries},
    domain::{Health, Leases, Lost, OperationRecords, Phase, Refusal},
    graph,
    scheduler::{Sweep, Tasks},
    settings::{Database as Chosen, Settings},
    store::{Access, Database, Secrets, SignInCode, StateFolder},
};
use amaru_contracts::Schemas;
use amaru_support::http::Curl;
use anyhow::{Context, Result, anyhow};
use chrono::Utc;
use serde_json::json;
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    sync::watch,
    time::{sleep, timeout},
};

/// How long running requests and tasks may take to finish after a stop
/// signal: less than the 10 seconds that `podman stop` waits before it kills.
const DRAIN_LIMIT: Duration = Duration::from_secs(8);

/// How long the database may take to close, after [`DRAIN_LIMIT`]: both together
/// stay below those 10 seconds.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

/// How often to look for work that ran out of time.
const SWEEP_EVERY: Duration = Duration::from_secs(1);

/// Run until a signal says to stop, then finish what is running.
pub async fn run(settings: &Settings) -> Result<()> {
    // First, so that a signal during the start is not lost.
    let mut signals = StopSignals::listen()?;
    // Held until everything below has ended.
    let folder = StateFolder::open(&settings.state_dir)?;
    // Before anything can ask for work: a schema this program does not know
    // ends the start. A stop does not wait for it: giving up is safe, as each
    // migration runs in a transaction.
    let (database, secrets) = tokio::select! {
        opened = start_store(settings, &folder) => opened?,
        signal = signals.next() => {
            log::write(Level::Info, "stopping", &[("signal", signal.into())]);
            log::write(Level::Info, "stopped", &[]);
            return Ok(());
        }
    };
    let result = serve_until_stopped(settings, &folder, &database, secrets, signals).await;
    close(&database).await;
    result?;
    log::write(Level::Info, "stopped", &[]);
    Ok(())
}

/// Close the database. One that does not answer is left as it is: it undoes a
/// transaction that was not committed. A single statement that waits for a lock
/// can still take effect later, as after a kill.
async fn close(database: &Database) {
    if timeout(CLOSE_LIMIT, database.close()).await.is_err() {
        log::write(Level::Error, "database_not_closed", &[]);
    }
}

/// Open what the store has, also the secrets: a missing key ends the start. Then
/// bring the built-in workflows up to those of this build, and end what the last
/// stop cut off.
async fn start_store(settings: &Settings, folder: &StateFolder) -> Result<(Database, Secrets)> {
    let database = open(settings, folder).await?;
    let secrets = Secrets::open(&database, &settings.key_file).await?;
    let built_in = graph::built_in().map_err(cause)?;
    let brought = Box::pin(database.bring_built_in(&built_in)).await;
    brought
        .map_err(cause)
        .context("cannot store the built-in workflows")?;
    let left = database.end_all(cut_off()).await.map_err(cause)?;
    if left > 0 {
        log::write(Level::Info, "operations_cut_off", &[("count", left.into())]);
    }
    end_own_leases(&database).await?;
    let marked = folders_of(settings).forget_marked(&database).await?;
    for problem in marked {
        // The next start tries again.
        log_failure("deleteAccount", &problem);
    }
    Ok((database, secrets))
}

/// This machine lost what it ran when Runtime stopped, whatever its Leases say.
async fn end_own_leases(database: &Database) -> Result<()> {
    let host = database.embedded_host().await.map_err(cause)?;
    let lost = database.end_lost(Lost::Host(&host), &graph::stored, Utc::now());
    let ended = lost.await.map_err(cause)?;
    if ended.count > 0 {
        let count = ("count", ended.count.into());
        log::write(Level::Info, "steps_cut_off", &[count]);
    }
    for (execution, problem) in ended.problems {
        // The others go on. The sweep tries this one again when it runs out.
        log_failure("endLease", &format!("Execution {execution}: {problem:?}"));
    }
    Ok(())
}

/// End what ran out of time, until the process stops. A stop does not wait for a
/// look: each Lease ends in a transaction, and the next start finds the others.
async fn end_due(database: Database, mut phase: watch::Receiver<Phase>) -> Result<()> {
    let looks = async {
        let mut sweep = Sweep::default();
        loop {
            for problem in sweep.run(&database, &graph::stored, Utc::now()).await {
                log_failure("endLease", &problem);
            }
            sleep(SWEEP_EVERY).await;
        }
    };
    tokio::select! {
        () = looks => {}
        _ = phase.wait_for(|phase| *phase == Phase::Stopping) => {}
    }
    Ok(())
}

/// Where the agent CLIs keep the sign-ins of the accounts.
fn folders_of(settings: &Settings) -> Folders {
    Folders::new(settings.state_dir.join("accounts"))
}

fn cause(refusal: Refusal) -> anyhow::Error {
    match refusal {
        Refusal::Failed(cause) => anyhow::Error::from_boxed(cause),
        other => anyhow!("{other:?}"),
    }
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

/// Make a code to sign in with, for whoever has the state folder. Runtime can
/// run: it reads the code when someone uses it.
pub fn sign_in_code(settings: &Settings) -> Result<String> {
    let folder = &settings.state_dir;
    let (code, _) = SignInCode::new(folder).create().with_context(|| {
        let folder = folder.display();
        format!("is {folder} the state folder of an amaru-runtime that was started before?")
    })?;
    Ok(code)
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

fn api_of(
    settings: &Settings,
    database: &Database,
    secrets: Secrets,
    phase: watch::Receiver<Phase>,
) -> Result<(Api, Programs)> {
    let code = SignInCode::new(&settings.state_dir);
    let find = find_in(secrets.clone());
    let programs = programs_of(settings, database, Arc::clone(&find));
    let api = Api {
        operations: Arc::new(programs.clone()),
        schemas: Schemas::new()?,
        health: health_of(phase.clone()),
        report: Arc::new(log_failure),
        operators: Arc::new(Access::new(database.clone(), code)),
        secrets: Arc::new(secrets),
        projects: Arc::new(database.clone()),
        setup: Arc::new(database.clone()),
        workflows: Arc::new(database.clone()),
        resources: Arc::new(database.clone()),
        roles: Arc::new(database.clone()),
        drivers: Arc::new(database.clone()),
        accounts: Arc::new(database.clone()),
        profiles: Arc::new(database.clone()),
        executions: Arc::new(database.clone()),
        has_command: Arc::new(has_command),
        machine: Arc::new(machine_of(settings)),
        forge: Arc::new(forge_with(find)),
        answers: Arc::new(database.clone()),
        checked: Checked::default(),
        stopped: Arc::new(move || Box::pin(stopping(phase.clone()))),
        names: settings.names.clone(),
        tries: Tries::default(),
        changes: Changes::default(),
    };
    Ok((api, programs))
}

fn machine_of(settings: &Settings) -> ThisMachine {
    ThisMachine {
        state_dir: settings.state_dir.clone(),
        engine: settings.engine,
        path: None,
    }
}

/// GitHub and the trackers, with the secrets that `secret` finds.
fn forge_with(secret: FindSecret) -> Forges {
    Forges {
        gh: "gh".to_owned(),
        http: Arc::new(Curl),
        secret,
    }
}

fn find_in(secrets: Secrets) -> FindSecret {
    let secrets = Arc::new(secrets);
    Arc::new(move |name| {
        let secrets = Arc::clone(&secrets);
        Box::pin(async move {
            let found = secrets.value(name).await;
            found.map_err(|e| Refusal::Failed(e.into()))
        })
    })
}

/// Runs the programs of operations, with the secrets that they need.
fn programs_of(settings: &Settings, database: &Database, find: FindSecret) -> Programs {
    let records = Arc::new(database.clone());
    Programs::new(records, folders_of(settings), find, Arc::new(log_failure))
}

/// Show a code in the log until someone signed in for the first time.
async fn invite(folder: &StateFolder, database: &Database) -> Result<()> {
    let code = SignInCode::new(folder.path());
    if !Access::new(database.clone(), code.clone())
        .was_used()
        .await?
    {
        let (code, until) = code.create()?;
        let fields = [("code", code.into()), ("until", until.to_rfc3339().into())];
        log::write(Level::Info, "sign_in", &fields);
    }
    Ok(())
}

async fn serve_until_stopped(
    settings: &Settings,
    folder: &StateFolder,
    database: &Database,
    secrets: Secrets,
    mut signals: StopSignals,
) -> Result<()> {
    let phase = watch::Sender::new(Phase::Starting);
    let mut tasks = Tasks::default();
    // Before it says that it started, as it cannot answer without them.
    let (api, programs) = api_of(settings, database, secrets, phase.subscribe())?;
    let listener = TcpListener::bind(settings.listen)
        .await
        .with_context(|| format!("cannot listen on {}", settings.listen))?;
    let address = listener.local_addr()?;
    tasks.start(serve(listener, api, programs.clone(), phase.subscribe()));
    tasks.start(end_due(database.clone(), phase.subscribe()));
    phase.send_replace(Phase::Ok);
    log_start(settings, folder, address, database.schema_version().await?);
    invite(folder, database).await?;
    let signal = tokio::select! {
        signal = signals.next() => signal,
        error = tasks.failed() => return Err(error),
    };
    log::write(Level::Info, "stopping", &[("signal", signal.into())]);
    phase.send_replace(Phase::Stopping);
    // Now, as a slow request can use up the time to finish.
    programs.halt();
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

fn log_failure(operation: &str, error: &str) {
    let fields = [("operation", operation.into()), ("error", error.into())];
    log::write(Level::Error, "request_failed", &fields);
}

/// Serve the API until the process stops, and then the requests it has.
async fn serve(
    listener: TcpListener,
    api: Api,
    programs: Programs,
    phase: watch::Receiver<Phase>,
) -> Result<()> {
    let changes = api.changes.clone();
    let served = axum::serve(listener, api::router(api))
        .with_graceful_shutdown(stopping(phase))
        .await;
    // Those whose caller hung up, before the database closes.
    changes.finish().await;
    // Now nothing starts another one.
    programs.stop().await;
    served.context("the HTTP server failed")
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

mod doctor;
#[cfg(test)]
mod tests;

pub use doctor::doctor;
