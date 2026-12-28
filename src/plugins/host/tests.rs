//! With a script in place of the process; `tests/serve.rs` runs the real one.

use super::*;
use crate::{plugins::Approval, testing::write_script};
use amaru_support::http::Curl;
use std::sync::atomic::{AtomicUsize, Ordering};

const POST: &str =
    r#"{"fetch":{"host":"api","method":"POST","path":"/say?token=x","headers":[],"body":null}}"#;

fn version() -> crate::plugins::PluginVersion {
    crate::plugins::PluginVersion {
        version: String::new(),
        digest: String::new(),
        source: String::new(),
        size: 0,
        manifest: amaru_plugin::manifest::Manifest::default(),
        approval: None,
        created_at: String::new(),
    }
}

/// Run a process that does `script` after it took its order.
async fn ran(script: &str, seconds: u64) -> (Result<Ran>, usize) {
    // Nothing listens there.
    ran_at("http://127.0.0.1:1", script, seconds).await
}

async fn ran_at(address: &str, script: &str, seconds: u64) -> (Result<Ran>, usize) {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("host");
    write_script(&program, &format!("#!/bin/sh\nread -r order\n{script}\n"));
    let writes = AtomicUsize::new(0);
    let call = Call {
        program: &program,
        file: b"file",
        input: Input::default(),
        timeout: Duration::from_secs(seconds),
        cancel: None,
        over: &|| false,
        before_write: &|_| {
            writes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    };
    let approval = Approval {
        hosts: [("api".to_owned(), address.to_owned())].into(),
        ..Approval::default()
    };
    let mut gate = Gate::new(&Curl, &version(), &approval, &|_| None);
    let ran = run(call, &mut gate).await;
    (ran, writes.into_inner())
}

fn failed(ran: Result<Ran>) -> String {
    let ended = ran.unwrap().ended;
    let Ended::Failed(why) = ended else {
        unreachable!("{ended:?}");
    };
    why
}

#[tokio::test]
async fn keeps_what_the_plugin_logs_and_asks_for() {
    let script = format!(
        "echo '\"ready\"'; echo '{{\"log\":\"hi\"}}'; echo '{POST}'; read -r a; echo '{POST}'; \
         read -r b; echo '{{\"ended\":{{\"completed\":\"{{}}\"}}}}'"
    );
    let (ran, writes) = ran(&script, 20).await;
    let ran = ran.unwrap();
    assert_eq!(ran.ended, Ended::Completed("{}".into()));
    assert_eq!(ran.log, ["hi"]);
    assert_eq!(ran.sent.len(), 2);
    assert_eq!(
        (ran.sent[0].path.as_str(), ran.sent[0].status),
        ("/say", None)
    );
    assert!(ran.sent[0].error.is_some());
    assert_eq!(writes, 1);
}

#[tokio::test]
async fn keeps_a_limited_number_of_requests() {
    let get = r#"{"fetch":{"host":"no","method":"GET","path":"/","headers":[],"body":null}}"#;
    let script = format!(
        "echo '\"ready\"'; for i in $(seq 200); do echo '{get}'; read -r a; done; \
         echo '{{\"ended\":{{\"completed\":\"{{}}\"}}}}'"
    );
    let sent = ran(&script, 20).await.0.unwrap().sent;
    assert_eq!(sent.len(), MAX_REQUESTS + 1);
    assert!(
        sent[MAX_REQUESTS]
            .error
            .as_ref()
            .unwrap()
            .contains("50 requests")
    );
}

#[tokio::test]
async fn keeps_a_request_that_the_end_of_the_step_cut_off() {
    // A server that takes the request and never answers.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", silent.local_addr().unwrap());
    let script = format!("echo '\"ready\"'; echo '{POST}'; sleep 30");
    let (ran, writes) = ran_at(&address, &script, 1).await;
    let ran = ran.unwrap();
    assert!(matches!(&ran.ended, Ended::Failed(why) if why.contains("did not finish")));
    assert_eq!((ran.sent.len(), ran.sent[0].status, writes), (1, None, 1));
}

#[tokio::test]
async fn a_process_that_goes_wrong_fails_the_step() {
    for (script, why) in [
        (
            r#"echo '{"broke":"no such import"}'"#,
            "cannot run: no such import",
        ),
        ("exit 3", "the process of the plugin stopped"),
        (
            r#"echo '"ready"'; echo nonsense"#,
            "the process of the plugin stopped",
        ),
        (
            r#"echo '"ready"'; echo '{"broke":"trap"}'"#,
            "stopped: trap",
        ),
        (r#"echo '"ready"'; sleep 30"#, "did not finish in 1 seconds"),
    ] {
        let failed = failed(ran(script, 1).await.0);
        assert!(failed.contains(why), "{script}: {failed}");
    }
}
