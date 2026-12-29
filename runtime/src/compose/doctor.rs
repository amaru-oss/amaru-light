//! The checks of `amaru-runtime doctor`.

use super::{api_of, cause, machine_of};
use crate::{
    adapters::signals::StopSignals,
    api,
    domain::{Diagnosis, Machine as _, Phase, Status},
    settings::{Database as Chosen, Settings},
    store::{Database, Looked, Secrets, StoreError},
};
use anyhow::{Result, bail};
use tokio::sync::watch;

/// Check what Runtime needs. It opens the database only to look, so another
/// process can be running, and Runtime makes nothing and brings nothing up to
/// date. An agent CLI that is asked who is signed in can write in the folder of
/// that account, if it has one.
pub async fn doctor(settings: &Settings) -> Result<Vec<Diagnosis>> {
    let mut signals = StopSignals::listen()?;
    // The programs that it asks do not get a Ctrl-C of the terminal: they end
    // when the checks are dropped.
    tokio::select! {
        all = look_at_all(settings) => all,
        signal = signals.next() => bail!("stopped by {signal}"),
    }
}

async fn look_at_all(settings: &Settings) -> Result<Vec<Diagnosis>> {
    let database = match look(settings).await {
        Ok(Looked::Ready(database)) => database,
        Ok(Looked::New) => {
            let detail = "the first start makes it";
            return with_machine(settings, "database", Status::Ok, detail).await;
        }
        Ok(Looked::Old) => {
            let detail = "the next start brings it up to date; until then, this cannot check the \
                          agent CLIs";
            return with_machine(settings, "database", Status::Warning, detail).await;
        }
        Err(why) => {
            let detail = format!("cannot open the database{}: {why}", place(settings));
            return with_machine(settings, "database", Status::Failed, &detail).await;
        }
    };
    let all = with_agents(settings, &database).await;
    database.close().await;
    all
}

async fn look(settings: &Settings) -> Result<Looked, StoreError> {
    match &settings.database {
        Chosen::Sqlite => Database::look_at_sqlite(&settings.state_dir).await,
        Chosen::Postgres(address) => Box::pin(Database::look_at_postgres(address)).await,
    }
}

fn place(settings: &Settings) -> String {
    match &settings.database {
        Chosen::Sqlite => format!(" in {}", settings.state_dir.display()),
        Chosen::Postgres(address) => format!(", {address:?}"),
    }
}

/// The checks of the machine, and what became of one part of the store.
async fn with_machine(
    settings: &Settings,
    id: &str,
    status: Status,
    detail: &str,
) -> Result<Vec<Diagnosis>> {
    let mut all = machine_of(settings).look().await.map_err(cause)?;
    let label = if id == "secrets" {
        "Secrets"
    } else {
        "Database"
    };
    // Its token can be a secret, which is in the database.
    let later = "not looked at: it needs the database";
    all.push(Diagnosis::new("forge", "Forge access", Status::Off, later));
    all.push(Diagnosis::new(id, label, status, detail));
    Ok(all)
}

async fn with_agents(settings: &Settings, database: &Database) -> Result<Vec<Diagnosis>> {
    let secrets = match Secrets::look(database, &settings.key_file).await {
        Ok(secrets) => secrets,
        Err(why) => {
            let why = format!("{why:#}");
            return with_machine(settings, "secrets", Status::Failed, &why).await;
        }
    };
    let phase = watch::Sender::new(Phase::Starting);
    let (api, _) = api_of(settings, database, secrets, phase.subscribe())?;
    api::look(&api).await.map_err(cause)
}
