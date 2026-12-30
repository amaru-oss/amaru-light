#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The program itself: it starts, answers, stops, and says why it cannot.

use amaru_runtime::{
    domain::{Command, Executions, Leases, Pinned, Project, ProjectText, Projects, StepState},
    graph,
    store::{Database, StateFolder},
};
use chrono::{TimeDelta, Utc};
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::Value;
use sqlx::{
    AssertSqlSafe, ConnectOptions, Connection, Executor, PgConnection, SqliteConnection,
    postgres::PgConnectOptions, sqlite::SqliteConnectOptions,
};
use std::{
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    net::TcpStream,
    process::{Child, ChildStderr, Command as Process},
    time::{sleep, timeout},
};

const LIMIT: Duration = Duration::from_secs(20);

const GRAPH: &str = r#"{
    "schemaVersion": 1, "start": "work",
    "nodes": [
        {"id": "work", "name": "Work", "kind": "agent", "contract": {"objective": "Do it"}},
        {"id": "done", "name": "Done", "kind": "terminal", "result": "success"}
    ],
    "edges": [{"id": "1", "from": "work", "to": "done", "on": "completed"}]
}"#;

struct Program {
    child: Child,
    log: Lines<BufReader<ChildStderr>>,
}

/// Puts a `gh` that fails in `folder/bin`: no test asks GitHub as whoever runs it.
fn without_github(folder: &Path) {
    let gh = folder.join("bin/gh");
    std::fs::create_dir_all(folder.join("bin")).unwrap();
    if !gh.exists() {
        // A script, not a link to `false`: macOS has no `/bin/false`.
        std::fs::write(&gh, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&gh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
}

impl Program {
    /// Start it with `settings` in a file in `folder`.
    fn start(folder: &Path, settings: &str) -> Self {
        std::fs::write(folder.join("runtime.yaml"), settings).unwrap();
        Self::start_again(folder, "")
    }

    /// Start it with the settings that are in `folder` already, and with
    /// PostgreSQL at `address`.
    fn start_again(folder: &Path, address: &str) -> Self {
        Self::command(folder, address, &[])
    }

    fn command(folder: &Path, address: &str, command: &[&str]) -> Self {
        Self::with_key(folder, address, command, "")
    }

    /// Start it with the key of the secrets in the file `key`; empty for the
    /// default.
    fn with_key(folder: &Path, address: &str, command: &[&str], key: &str) -> Self {
        without_github(folder);
        // A relative path, as a person gives it.
        let mut child = Process::new(env!("CARGO_BIN_EXE_amaru-runtime"))
            .args(["--config", "runtime.yaml"])
            .args(command)
            .env("PATH", format!("{}/bin:/usr/bin:/bin", folder.display()))
            .env("AMARU_RUNTIME_KEY_FILE", key)
            .env("AMARU_RUNTIME_DATABASE_URL", address)
            .current_dir(folder)
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let log = BufReader::new(child.stderr.take().unwrap()).lines();
        Self { child, log }
    }

    /// The next entry of its log, which has to be `event`.
    async fn entry(&mut self, event: &str) -> Value {
        let line = timeout(LIMIT, self.log.next_line()).await.unwrap().unwrap();
        let entry: Value = serde_json::from_str(&line.expect("the log ended")).unwrap();
        assert_eq!(entry["event"], event, "{entry}");
        entry
    }

    fn signal(&self, signal: Signal) {
        let pid = i32::try_from(self.child.id().unwrap()).unwrap();
        kill(Pid::from_raw(pid), signal).unwrap();
    }

    async fn code(&mut self) -> Option<i32> {
        timeout(LIMIT, self.child.wait())
            .await
            .unwrap()
            .unwrap()
            .code()
    }
}

/// `GET path`: the status line and the body.
async fn get(address: &str, path: &str) -> (String, String) {
    send(address, address, "GET", path, "").await
}

async fn send(address: &str, host: &str, method: &str, path: &str, body: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let length = body.len();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap().into(), body.into())
}

const SETTINGS: &str = "state_dir: state\nlisten: 127.0.0.1:0\n";

#[tokio::test]
async fn starts_reports_its_health_and_stops() {
    for signal in [Signal::SIGTERM, Signal::SIGINT] {
        let dir = tempfile::tempdir().unwrap();
        let mut program = Program::start(dir.path(), SETTINGS);
        let started = program.entry("started").await;
        let state = dir.path().canonicalize().unwrap().join("state");
        assert_eq!(started["stateDir"], state.to_str().unwrap());
        let address = started["listen"].as_str().unwrap();

        let (status, body) = get(address, "/v1/health").await;
        assert_eq!(status, "HTTP/1.1 200 OK");
        let health: Value = serde_json::from_str(&body).unwrap();
        // The fields of the contract's Health.json, which allows no others.
        let fields: Vec<&String> = health.as_object().unwrap().keys().collect();
        let expected = ["runtimeVersion", "startedAt", "status", "uptimeSeconds"];
        assert_eq!(fields, expected);
        assert_eq!(health["status"], "ok");
        assert_eq!(health["runtimeVersion"], env!("CARGO_PKG_VERSION"));
        assert!(health["uptimeSeconds"].is_u64());
        let started_at = health["startedAt"].as_str().unwrap();
        chrono::DateTime::parse_from_rfc3339(started_at).unwrap();
        let (status, body) = get(address, "/v1/info").await;
        assert_eq!(status, "HTTP/1.1 401 Unauthorized");
        let error: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(error["error"]["code"], "unauthorized");

        program.entry("sign_in").await;
        program.signal(signal);
        assert_eq!(program.entry("stopping").await["signal"], signal.as_str());
        program.entry("stopped").await;
        assert_eq!(program.code().await, Some(0));
        assert!(TcpStream::connect(address).await.is_err());
    }
}

#[tokio::test]
async fn a_second_process_on_the_same_state_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = Program::start(dir.path(), SETTINGS);
    let started = first.entry("started").await;
    let mut second = Program::start(dir.path(), SETTINGS);
    let failed = second.entry("failed").await;
    let error = failed["error"].as_str().unwrap();
    assert!(error.contains("another amaru-runtime"), "{error}");
    assert_eq!(second.code().await, Some(1));
    let address = started["listen"].as_str().unwrap();
    assert!(get(address, "/v1/health").await.0.contains("200"));

    // A kill leaves the file, not the lock.
    first.signal(Signal::SIGKILL);
    first.code().await;
    Program::start(dir.path(), SETTINGS).entry("started").await;
}

#[tokio::test]
async fn bad_settings_stop_the_start_without_showing_a_password() {
    let dir = tempfile::tempdir().unwrap();
    for (settings, reason) in [
        ("intake: true", "intake"),
        ("database: postgres://me:hush@db/amaru", "sqlite"),
        ("database: postgres", "AMARU_RUNTIME_DATABASE_URL"),
        ("listen: 127.0.0.1", "listen"),
    ] {
        let mut program = Program::start(dir.path(), settings);
        let failed = program.entry("failed").await.to_string();
        assert!(failed.contains(reason), "{failed}");
        assert!(failed.contains("runtime.yaml"), "{failed}");
        assert!(!failed.contains("hush"), "{failed}");
        assert_eq!(program.code().await, Some(1));
    }
}

#[tokio::test]
async fn a_port_in_use_is_named() {
    let taken = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = taken.local_addr().unwrap().to_string();
    let dir = tempfile::tempdir().unwrap();
    let settings = format!("state_dir: state\nlisten: {address}\n");
    let mut program = Program::start(dir.path(), &settings);
    let failed = program.entry("failed").await.to_string();
    assert!(failed.contains(&address), "{failed}");
    assert_eq!(program.code().await, Some(1));
}

/// Ctrl-C on `amaru-runtime 2>&1 | jq .` ends the reader of the log too.
#[tokio::test]
async fn a_log_that_nobody_reads_does_not_cut_the_stop_short() {
    let dir = tempfile::tempdir().unwrap();
    let mut program = Program::start(dir.path(), SETTINGS);
    program.entry("started").await;
    drop(program.log);
    let pid = i32::try_from(program.child.id().unwrap()).unwrap();
    kill(Pid::from_raw(pid), Signal::SIGTERM).unwrap();
    let ended = timeout(LIMIT, program.child.wait()).await.unwrap();
    assert_eq!(ended.unwrap().code(), Some(0));
}

/// SQLite cannot open such a path. Linux only: macOS refuses to make a folder
/// whose name is not UTF-8.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_state_folder_that_is_not_utf8_is_refused_with_the_reason() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(OsStr::from_bytes(b"not-utf8-\xff"));
    std::fs::create_dir(&folder).unwrap();
    let mut program = Program::start(&folder, SETTINGS);
    let failed = program.entry("failed").await.to_string();
    assert!(failed.contains("must be valid UTF-8"), "{failed}");
    assert_eq!(program.code().await, Some(1));
}

/// The lock of the folder decides, before either opens the database.
#[tokio::test]
async fn two_starts_at_once_make_one_database() {
    let dir = tempfile::tempdir().unwrap();
    // Written once: a second write could empty the file while the first reads.
    std::fs::write(dir.path().join("runtime.yaml"), SETTINGS).unwrap();
    let mut both = [(); 2].map(|()| Program::start_again(dir.path(), ""));
    let mut events = Vec::new();
    for program in &mut both {
        let line = timeout(LIMIT, program.log.next_line()).await.unwrap();
        let entry: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
        events.push(entry["event"].as_str().unwrap().to_owned());
    }
    events.sort();
    assert_eq!(events, ["failed", "started"]);
    drop(both);
}

#[tokio::test]
async fn the_database_stays_for_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    for _ in 0..2 {
        let mut program = Program::start(dir.path(), SETTINGS);
        let started = program.entry("started").await;
        assert_eq!(started["database"], "sqlite");
        assert_eq!(started["schemaVersion"], 16);
        // Nobody signed in yet, so each start shows a code.
        program.entry("sign_in").await;
        program.signal(Signal::SIGTERM);
        assert_eq!(program.code().await, Some(0));
        assert!(dir.path().join("state/runtime.db").exists());
        // Closed in order: nothing is left in the log of SQLite.
        assert!(!dir.path().join("state/runtime.db-wal").exists());
    }
}

async fn add_project(db: &Database) -> String {
    let command = Command {
        operation: "createProject",
        key: "k".into(),
        digest: [0; 32],
    };
    let text = ProjectText {
        json: "{}",
        profiles: &[],
        own_accounts: false,
    };
    let answer = |project: Project| Ok(project.id);
    let added = Projects::create(db, command, "acme/app", text, &answer);
    added.await.unwrap()
}

async fn start_execution(db: &Database) -> String {
    let project = add_project(db).await;
    let with = Pinned {
        project: &project,
        ticket: "t",
        workflow: "w",
        version: 1,
        graph: GRAPH,
        graph_digest: "",
        published_at: Utc::now(),
        settings: "{}",
        settings_digest: "",
    };
    let started = Executions::start(db, with, &graph::stored).await;
    started.unwrap()
}

/// Leave a Step that this machine runs in the database, as a kill does.
async fn leave_a_running_step(state: &Path) -> String {
    let folder = StateFolder::open(state).unwrap();
    let db = Database::sqlite(&folder).await.unwrap();
    let id = start_execution(&db).await;
    let host = db.embedded_host().await.unwrap();
    let hour = (Utc::now(), TimeDelta::hours(1));
    let lease = db.lease((&id, 1), &host, &graph::stored, hour).await;
    let claim = lease.unwrap().claim;
    let started = db.started(&claim, &graph::stored, (Utc::now(), None)).await;
    started.unwrap();
    db.close().await;
    id
}

/// Its Lease is good for an hour, but the process that ran it is gone.
#[tokio::test]
async fn a_step_that_ran_waits_for_a_person_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let id = leave_a_running_step(&state).await;
    let mut program = Program::start(dir.path(), SETTINGS);
    assert_eq!(program.entry("steps_cut_off").await["count"], 1);
    program.entry("started").await;
    program.signal(Signal::SIGTERM);
    assert_eq!(program.code().await, Some(0));
    let folder = StateFolder::open(&state).unwrap();
    let db = Database::sqlite(&folder).await.unwrap();
    let kept = Executions::get(&db, &id).await.unwrap();
    assert_eq!(kept.execution.attempts[0].state, StepState::Interrupted);
}

/// Wait until the first attempt of the Execution has this state.
async fn wait_for_state(db: &mut SqliteConnection, id: &str, state: &str) {
    const GET: &str = "SELECT state FROM attempts WHERE execution_id = $1 AND number = 1";
    let is_there = async {
        loop {
            let get = sqlx::query_scalar(GET).bind(id);
            let found: String = get.fetch_one(&mut *db).await.unwrap();
            if found == state {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(LIMIT, is_there).await.unwrap();
}

/// The Host is another one, so the start leaves its Lease alone. That runs out
/// after the first look, so one look is not enough.
#[tokio::test]
async fn a_lease_that_runs_out_is_ended_while_it_runs() {
    const FAR: &str = "INSERT INTO hosts SELECT 'far', 'Far', 0, created_at FROM hosts";
    const GIVE: &str = "UPDATE leases SET host_id = 'far'";
    const SET: &str = "UPDATE leases SET expires_at = $1";
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let id = leave_a_running_step(&state).await;
    let file = SqliteConnectOptions::new().filename(state.join("runtime.db"));
    let mut db = SqliteConnection::connect_with(&file).await.unwrap();
    for change in [FAR, GIVE] {
        sqlx::query(change).execute(&mut db).await.unwrap();
    }
    let mut program = Program::start(dir.path(), SETTINGS);
    program.entry("started").await;
    let soon = Utc::now() + TimeDelta::seconds(3);
    let set = sqlx::query(SET).bind(soon);
    set.execute(&mut db).await.unwrap();
    wait_for_state(&mut db, &id, "running").await;
    wait_for_state(&mut db, &id, "interrupted").await;
    assert!(Utc::now() >= soon);
    db.close().await.unwrap();
    program.signal(Signal::SIGTERM);
    assert_eq!(program.code().await, Some(0));
}

/// A database of its own on the test server.
async fn own_postgres(name: &str) -> PgConnectOptions {
    let url = std::env::var("AMARU_TEST_POSTGRES").expect("AMARU_TEST_POSTGRES");
    let server: PgConnectOptions = url.parse().unwrap();
    let mut db = PgConnection::connect_with(&server).await.unwrap();
    for sql in [
        format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
        format!("CREATE DATABASE {name}"),
    ] {
        db.execute(AssertSqlSafe(sql)).await.unwrap();
    }
    server.database(name)
}

/// Another session holds what the program looks at each second, so a statement of
/// it waits.
#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn a_statement_that_waits_in_postgres_does_not_hold_up_the_stop() {
    let own = own_postgres("amaru_test_stop").await;
    let dir = tempfile::tempdir().unwrap();
    let settings = format!("{SETTINGS}database: postgres\n");
    std::fs::write(dir.path().join("runtime.yaml"), settings).unwrap();
    let mut program = Program::start_again(dir.path(), own.to_url_lossy().as_str());
    program.entry("started").await;
    let mut other = PgConnection::connect_with(&own).await.unwrap();
    let hold = "BEGIN; LOCK TABLE leases IN ACCESS EXCLUSIVE MODE";
    other.execute(hold).await.unwrap();
    sleep(Duration::from_millis(1500)).await;
    let before = Instant::now();
    program.signal(Signal::SIGTERM);
    assert_eq!(program.code().await, Some(0));
    // `podman stop` kills after 10 seconds.
    assert!(before.elapsed() < Duration::from_secs(10));
    for event in ["sign_in", "stopping", "database_not_closed", "stopped"] {
        program.entry(event).await;
    }
}

/// Runtime has to start, so that a person can look at it.
#[tokio::test]
async fn an_execution_that_cannot_be_read_does_not_end_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let id = leave_a_running_step(&state).await;
    let file = SqliteConnectOptions::new().filename(state.join("runtime.db"));
    let mut other = SqliteConnection::connect_with(&file).await.unwrap();
    let broken = sqlx::query("UPDATE executions SET graph = '{}'");
    broken.execute(&mut other).await.unwrap();
    other.close().await.unwrap();
    let mut program = Program::start(dir.path(), SETTINGS);
    let failed = program.entry("request_failed").await;
    assert_eq!(failed["operation"], "endLease");
    assert!(failed["error"].as_str().unwrap().contains(&id));
    program.entry("started").await;
}

/// While another program holds the database, the start waits for it. A signal
/// ends that wait.
#[tokio::test]
async fn a_stop_does_not_wait_for_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir(&state).unwrap();
    let file = SqliteConnectOptions::new()
        .filename(state.join("runtime.db"))
        .create_if_missing(true);
    let mut other = SqliteConnection::connect_with(&file).await.unwrap();
    other.execute("BEGIN EXCLUSIVE").await.unwrap();

    let mut program = Program::start(dir.path(), SETTINGS);
    // It listens for signals before it takes the lock of the folder.
    timeout(LIMIT, async {
        while !state.join("lock").exists() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    program.signal(Signal::SIGTERM);
    // Not `failed`, which comes when the wait for the database is over.
    program.entry("stopping").await;
    program.entry("stopped").await;
    assert_eq!(program.code().await, Some(0));
}

#[tokio::test]
async fn a_database_that_does_not_open_is_named_without_its_password() {
    let dir = tempfile::tempdir().unwrap();
    let settings = "state_dir: state\nlisten: 127.0.0.1:0\ndatabase: postgres\n";
    std::fs::write(dir.path().join("runtime.yaml"), settings).unwrap();
    // Nothing listens on this port.
    let mut program = Program::start_again(dir.path(), "postgres://me:hush@127.0.0.1:1/x");
    let failed = program.entry("failed").await.to_string();
    assert!(failed.contains("PostgreSQL at 127.0.0.1"), "{failed}");
    assert!(!failed.contains("hush"), "{failed}");
    assert_eq!(program.code().await, Some(1));
}

#[tokio::test]
async fn the_commands_for_secrets_need_a_stopped_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("state/secret.key");
    let mut running = Program::start(dir.path(), SETTINGS);
    running.entry("started").await;
    running.entry("sign_in").await;
    let first = std::fs::read_to_string(&key).unwrap();
    let change = ["secrets", "change-key"];

    let mut refused = Program::command(dir.path(), "", &change);
    let failed = refused.entry("failed").await.to_string();
    assert!(failed.contains("another amaru-runtime"), "{failed}");
    assert_eq!(std::fs::read_to_string(&key).unwrap(), first);

    running.signal(Signal::SIGTERM);
    assert_eq!(running.code().await, Some(0));
    let mut changed = Program::command(dir.path(), "", &change);
    changed.entry("key_changed").await;
    assert_eq!(changed.code().await, Some(0));
    assert_ne!(std::fs::read_to_string(&key).unwrap(), first);

    // Without --yes nothing is deleted.
    let mut careless = Program::command(dir.path(), "", &["secrets", "forget-all"]);
    assert_eq!(careless.code().await, Some(2));
    let sure = ["secrets", "forget-all", "--yes"];
    let mut forgotten = Program::command(dir.path(), "", &sure);
    assert_eq!(forgotten.entry("secrets_deleted").await["count"], 0);
    assert_eq!(forgotten.code().await, Some(0));
    Program::start(dir.path(), SETTINGS).entry("started").await;
}

/// Put a Podman that works in `bin`, and a `gh` that is signed in.
fn stand_ins(bin: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(bin).unwrap();
    let podman = r#"test "$1" = info || exit 127
echo '{"host":{"cgroupControllers":["cpu","memory","pids"],"security":{"rootless":true}},"version":{"Version":"5"}}'"#;
    let gh = r#"echo '{"login":"amaru-bot"}'"#;
    for (name, script) in [("podman", podman), ("gh", gh)] {
        let file = bin.join(name);
        // `without_github` may have put its failing `gh` there already.
        let _ = std::fs::remove_file(&file);
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        let executable = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&file, executable).unwrap();
    }
}

/// Run `doctor` with those stand-ins: its code, and what it says.
async fn doctor(folder: &Path, address: &str, key: &str) -> (Option<i32>, String) {
    doctor_with(folder, address, key, &std::env::temp_dir()).await
}

/// The same with the folder `temporary` for temporary files.
async fn doctor_with(
    folder: &Path,
    address: &str,
    key: &str,
    temporary: &Path,
) -> (Option<i32>, String) {
    stand_ins(&folder.join("bin"));
    let output = Process::new(env!("CARGO_BIN_EXE_amaru-runtime"))
        .args(["--config", "runtime.yaml", "doctor"])
        .env("PATH", format!("{}/bin:/usr/bin:/bin", folder.display()))
        .env("AMARU_RUNTIME_DATABASE_URL", address)
        .env("AMARU_RUNTIME_KEY_FILE", key)
        .env("TMPDIR", temporary)
        .current_dir(folder)
        .output();
    let output = timeout(LIMIT, output).await.unwrap().unwrap();
    assert!(output.stderr.is_empty(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    (output.status.code(), said)
}

#[tokio::test]
async fn doctor_says_what_is_missing_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("runtime.yaml"), SETTINGS).unwrap();
    let (code, said) = doctor(dir.path(), "", "").await;
    assert!(
        said.contains("Database: the first start makes it"),
        "{said}"
    );
    assert!(!said.contains("FAIL"), "{said}");
    assert_eq!(code, Some(0));
    assert!(!dir.path().join("state").exists());

    // While Runtime runs.
    let mut running = Program::start(dir.path(), SETTINGS);
    running.entry("started").await;
    running.entry("sign_in").await;
    let (code, said) = doctor(dir.path(), "", "").await;
    assert!(said.contains("FAIL  Agent CLIs: there is none"), "{said}");
    assert!(said.contains("ok    Database: it answers"), "{said}");
    let github = "ok    Forge access: signed in to GitHub as amaru-bot";
    assert!(said.contains(github), "{said}");
    assert_eq!(said.matches("FAIL").count(), 1, "{said}");
    assert_eq!(code, Some(1));
    running.signal(Signal::SIGTERM);
    assert_eq!(running.code().await, Some(0));
}

#[tokio::test]
async fn doctor_ends_what_it_waits_for() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("runtime.yaml"), SETTINGS).unwrap();
    let asked = dir.path().join("asked");
    let script = format!("#!/bin/sh\necho $$ > {}\nexec sleep 60\n", asked.display());
    script_at(&dir.path().join("podman"), &script).await;
    without_github(dir.path());
    let path = dir.path().display();
    let mut child = Process::new(env!("CARGO_BIN_EXE_amaru-runtime"))
        .args(["--config", "runtime.yaml", "doctor"])
        .env("PATH", format!("{path}:{path}/bin:/usr/bin:/bin"))
        .current_dir(dir.path())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let pid = written(&asked).await;
    let doctor = Pid::from_raw(i32::try_from(child.id().unwrap()).unwrap());
    kill(doctor, Signal::SIGINT).unwrap();
    let end = timeout(LIMIT, child.wait()).await.unwrap().unwrap();
    assert_eq!(end.code(), Some(1));
    is_gone(pid).await;
}

/// A process that was killed is gone a moment later.
async fn is_gone(pid: Pid) {
    let gone = async {
        while kill(pid, None).is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    let gone = timeout(Duration::from_secs(4), gone).await;
    assert!(gone.is_ok(), "{pid} still runs");
}

/// The id of a process, once it is in `file`.
async fn written(file: &Path) -> Pid {
    let start = std::time::Instant::now();
    loop {
        let said = std::fs::read_to_string(file).unwrap_or_default();
        if let Some(pid) = said.strip_suffix('\n') {
            return Pid::from_raw(pid.parse().unwrap());
        }
        assert!(start.elapsed() < LIMIT, "it did not start");
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn doctor_names_a_database_that_does_not_open_without_its_password() {
    let dir = tempfile::tempdir().unwrap();
    let settings = "state_dir: state\ndatabase: postgres\n";
    std::fs::write(dir.path().join("runtime.yaml"), settings).unwrap();
    // Nothing listens on this port.
    let (code, said) = doctor(dir.path(), "postgres://me:hush@127.0.0.1:1/x", "").await;
    assert_eq!(code, Some(1));
    assert!(said.contains("FAIL  Database: cannot open"), "{said}");
    assert!(said.contains("PostgreSQL at 127.0.0.1"), "{said}");
    assert!(!said.contains("hush"), "{said}");
    // The rest is still looked at.
    assert!(said.contains("ok    Running a container"), "{said}");
}

#[tokio::test]
async fn doctor_says_that_the_key_of_the_secrets_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = Program::start(dir.path(), SETTINGS);
    first.entry("started").await;
    first.entry("sign_in").await;
    first.signal(Signal::SIGTERM);
    assert_eq!(first.code().await, Some(0));
    // A key file is not made: the next start would take it for the key.
    let other = dir.path().join("other.key");
    let (_, said) = doctor(dir.path(), "", other.to_str().unwrap()).await;
    assert!(said.contains("ok    Database"), "{said}");
    assert!(!other.exists());

    let file = SqliteConnectOptions::new().filename(dir.path().join("state/runtime.db"));
    let mut database = SqliteConnection::connect_with(&file).await.unwrap();
    let secret = "INSERT INTO secrets (name, key_id, sealed, updated_at) \
        VALUES ('KEY', 'another', x'00', '2026-01-01T00:00:00Z')";
    database.execute(secret).await.unwrap();
    database.close().await.unwrap();

    let (code, said) = doctor(dir.path(), "", "").await;
    assert_eq!(code, Some(1));
    assert!(said.contains("FAIL  Secrets: the key file"), "{said}");
    let (_, said) = doctor(dir.path(), "", other.to_str().unwrap()).await;
    assert!(said.contains("other.key is missing"), "{said}");
}

#[tokio::test]
async fn the_key_can_be_outside_the_state_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("runtime.yaml"), SETTINGS).unwrap();
    std::fs::create_dir(dir.path().join("keys")).unwrap();
    let mut program = Program::with_key(dir.path(), "", &[], "keys/runtime.key");
    program.entry("started").await;
    assert!(dir.path().join("keys/runtime.key").exists());
    assert!(!dir.path().join("state/secret.key").exists());
}

/// The code of the log signs in once. After that, only the command makes one,
/// also while Runtime runs, and no start shows one again.
#[tokio::test]
async fn a_person_signs_in_with_a_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut program = Program::start(dir.path(), SETTINGS);
    let started = program.entry("started").await;
    let address = started["listen"].as_str().unwrap();
    let shown = program.entry("sign_in").await;
    let sign_in = async |code: &str| {
        let body = serde_json::json!({ "code": code }).to_string();
        send(address, address, "POST", "/v1/auth/session", &body)
            .await
            .0
    };
    let first = shown["code"].as_str().unwrap();
    assert_eq!(sign_in(first).await, "HTTP/1.1 201 Created");
    assert_eq!(sign_in(first).await, "HTTP/1.1 401 Unauthorized");

    let made = Process::new(env!("CARGO_BIN_EXE_amaru-runtime"))
        .args(["--config", "runtime.yaml", "sign-in"])
        .current_dir(dir.path())
        .output();
    let made = made.await.unwrap();
    assert!(made.status.success(), "{made:?}");
    let code = String::from_utf8(made.stdout).unwrap();
    assert_eq!(sign_in(code.trim()).await, "HTTP/1.1 201 Created");

    program.signal(Signal::SIGTERM);
    program.entry("stopping").await;
    program.entry("stopped").await;
    program.code().await;
    let mut again = Program::start_again(dir.path(), "");
    again.entry("started").await;
    again.signal(Signal::SIGTERM);
    again.entry("stopping").await;
}

#[tokio::test]
async fn a_code_needs_the_state_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("runtime.yaml"), SETTINGS).unwrap();
    let mut program = Program::command(dir.path(), "", &["sign-in"]);
    let failed = program.entry("failed").await.to_string();
    assert!(failed.contains("state folder"), "{failed}");
    assert_eq!(program.code().await, Some(1));
}

#[tokio::test]
async fn a_name_of_the_settings_reaches_it() {
    let dir = tempfile::tempdir().unwrap();
    let settings = format!("{SETTINGS}names: [amaru.example.org]\n");
    let mut program = Program::start(dir.path(), &settings);
    let started = program.entry("started").await;
    let address = started["listen"].as_str().unwrap();
    for (host, expected) in [("amaru.example.org", "200"), ("other.example.org", "403")] {
        let (status, _) = send(address, host, "GET", "/v1/health", "").await;
        assert!(status.contains(expected), "{host}: {status}");
    }
}

/// A person who signed in, with the headers for the requests that follow.
struct Session {
    address: String,
    headers: String,
}

impl Session {
    async fn new(address: &str, code: &str) -> Self {
        let mut session = Self {
            address: address.to_owned(),
            headers: String::new(),
        };
        let body = serde_json::json!({ "code": code });
        let (head, answer) = session.ask("POST", "/v1/auth/session", &body).await;
        let cookie = head.lines().find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            name.eq_ignore_ascii_case("set-cookie").then_some(value)
        });
        let cookie = cookie.unwrap().split(';').next().unwrap();
        let csrf = answer["csrfToken"].as_str().unwrap();
        session.headers = format!("Cookie: {cookie}\r\nX-Amaru-CSRF: {csrf}\r\n");
        session
    }

    async fn ask(&self, method: &str, path: &str, body: &Value) -> (String, Value) {
        let (address, headers, body) = (&self.address, &self.headers, body.to_string());
        let mut stream = TcpStream::connect(address).await.unwrap();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n{headers}\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        (head.into(), serde_json::from_str(body).unwrap())
    }

    /// Install a CLI with the npm in `folder`; the operation and the id of the
    /// process, once that runs.
    async fn install(&self, folder: &Path, name: &str) -> (String, Pid) {
        let path = format!("{}:/usr/bin:/bin", folder.display());
        let driver = serde_json::json!({
            "idempotencyKey": name, "name": name, "driver": "codex",
            "environment": { "PATH": { "value": path } }
        });
        let (head, driver) = self.ask("POST", "/v1/agent-drivers", &driver).await;
        assert!(head.starts_with("HTTP/1.1 201"), "{driver}");
        let id = driver["id"].as_str().unwrap();
        let install = format!("/v1/agent-drivers/{id}/install");
        let key = serde_json::json!({ "idempotencyKey": name });
        let (_, started) = self.ask("POST", &install, &key).await;
        let id = started["operationId"].as_str().unwrap();
        let operation = format!("/v1/operations/{id}");
        let output = loop {
            let (_, now) = self.ask("GET", &operation, &Value::Null).await;
            assert_eq!(now["state"], "running", "{now}");
            let output = now["output"].as_str().unwrap().to_owned();
            if output.ends_with('\n') {
                break output;
            }
            sleep(Duration::from_millis(20)).await;
        };
        // Runtime's own variables are not for the program.
        let pid = output.strip_prefix("none none ").unwrap();
        (operation, Pid::from_raw(pid.trim().parse().unwrap()))
    }

    /// Add an account of the `codex` in `folder`; its id.
    async fn add_account(&self, folder: &Path) -> String {
        let driver = serde_json::json!({
            "idempotencyKey": "a", "name": "codex", "driver": "codex",
            "environment": { "PATH": { "value": format!("{}:/usr/bin:/bin", folder.display()) } }
        });
        let (_, driver) = self.ask("POST", "/v1/agent-drivers", &driver).await;
        let account = serde_json::json!({
            "idempotencyKey": "a", "name": "work", "driverId": driver["id"], "method": "browser"
        });
        let (_, account) = self.ask("POST", "/v1/accounts", &account).await;
        account["id"].as_str().unwrap().to_owned()
    }

    async fn is_cut_off(&self, operation: &str) {
        let (_, end) = self.ask("GET", operation, &Value::Null).await;
        assert_eq!(end["state"], "failed", "{end}");
        assert_eq!(end["error"]["code"], "interrupted");
    }
}

/// An `npm` in `folder` that says what it has of Runtime and its own process.
async fn slow_npm(folder: &Path) {
    let script = "#!/bin/sh\n\
        echo ${AMARU_RUNTIME_DATABASE_URL-none} ${AMARU_RUNTIME_KEY_FILE-none} $$\n\
        exec sleep 60\n";
    script_at(&folder.join("npm"), script).await;
}

/// A program at `place`.
async fn script_at(place: &Path, script: &str) {
    // Written here, a program that another test starts meanwhile could hold it
    // open, and running it would fail with "Text file busy".
    let mut write = Process::new("sh");
    write.args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"]);
    assert!(
        write
            .arg(place)
            .arg(script)
            .status()
            .await
            .unwrap()
            .success()
    );
}

/// Start Runtime for the first time, and sign in.
async fn first_start(folder: &Path) -> (Program, Session) {
    let mut program = Program::start(folder, SETTINGS);
    let address = program.entry("started").await["listen"].clone();
    let code = program.entry("sign_in").await["code"].clone();
    let session = Session::new(address.as_str().unwrap(), code.as_str().unwrap()).await;
    (program, session)
}

#[tokio::test]
async fn a_stop_ends_an_install() {
    let dir = tempfile::tempdir().unwrap();
    slow_npm(dir.path()).await;
    let (mut program, mut session) = first_start(dir.path()).await;
    let (operation, pid) = session.install(dir.path(), "codex").await;
    // A request that never ends takes all the time that a stop has.
    let mut slow = TcpStream::connect(&session.address).await.unwrap();
    let head = format!(
        "POST /v1/auth/session HTTP/1.1\r\nHost: {}\r\n\
         Content-Type: application/json\r\nContent-Length: 9\r\n\r\n{{",
        session.address
    );
    slow.write_all(head.as_bytes()).await.unwrap();
    sleep(Duration::from_millis(200)).await;
    program.signal(Signal::SIGTERM);
    program.entry("stopping").await;
    is_gone(pid).await;
    program.code().await;

    let mut program = Program::start_again(dir.path(), "");
    let started = program.entry("started").await;
    session.address = started["listen"].as_str().unwrap().into();
    session.is_cut_off(&operation).await;
}

#[tokio::test]
async fn an_account_with_a_folder_needs_no_temporary_one() {
    let dir = tempfile::tempdir().unwrap();
    let (mut program, session) = first_start(dir.path()).await;
    script_at(&dir.path().join("codex"), "#!/bin/sh\n").await;
    let account = session.add_account(dir.path()).await;
    program.signal(Signal::SIGTERM);
    assert_eq!(program.code().await, Some(0));
    let nowhere = dir.path().join("nowhere");
    let (_, said) = doctor_with(dir.path(), "", "", &nowhere).await;
    assert!(said.contains("FAIL  Account work: cannot tell"), "{said}");

    let own = dir.path().join("state/accounts").join(account);
    std::fs::create_dir_all(own).unwrap();
    let (_, said) = doctor_with(dir.path(), "", "", &nowhere).await;
    assert!(said.contains("ok    Account work: signed in"), "{said}");
}

#[tokio::test]
async fn a_stop_does_not_wait_for_a_check() {
    let dir = tempfile::tempdir().unwrap();
    let (mut program, session) = first_start(dir.path()).await;
    let asked = dir.path().join("asked");
    let script = format!("#!/bin/sh\necho $$ > {}\nexec sleep 60\n", asked.display());
    script_at(&dir.path().join("codex"), &script).await;
    session.add_account(dir.path()).await;
    let look = async {
        let (head, _) = session.ask("GET", "/v1/diagnostics", &Value::Null).await;
        head
    };
    let stop = async {
        let pid = written(&asked).await;
        program.signal(Signal::SIGTERM);
        (pid, program.code().await)
    };
    let (head, (pid, code)) = tokio::join!(look, stop);
    assert!(head.starts_with("HTTP/1.1 500"), "{head}");
    assert_eq!(code, Some(0));
    is_gone(pid).await;
}

#[tokio::test]
async fn an_install_does_not_run_after_a_kill_and_a_start() {
    let dir = tempfile::tempdir().unwrap();
    slow_npm(dir.path()).await;
    let (mut program, mut session) = first_start(dir.path()).await;
    let (operation, pid) = session.install(dir.path(), "codex").await;
    program.signal(Signal::SIGKILL);
    program.code().await;
    // Runtime could not end it.
    kill(pid, Signal::SIGKILL).unwrap();
    // It was also about to delete an account with its sign-in.
    let accounts = dir.path().join("state/accounts");
    let left = accounts.join("01ARYZ6S41TSV4RRFFQ69G5FAV");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.with_extension("deleted"), "").unwrap();

    let mut program = Program::start_again(dir.path(), "");
    assert_eq!(program.entry("operations_cut_off").await["count"], 1);
    let started = program.entry("started").await;
    assert_eq!(std::fs::read_dir(accounts).unwrap().count(), 0);
    session.address = started["listen"].as_str().unwrap().into();
    session.is_cut_off(&operation).await;
}
