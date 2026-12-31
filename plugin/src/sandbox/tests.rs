use super::*;
use crate::{
    protocol::Response,
    stand_in::{Act, file},
};
use std::sync::{Arc, Mutex};

/// What the process says, for a test to read.
#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a plugin that does `act` says, with `answers` to its requests.
fn said(act: Act<'_>, input: Option<Input>, answers: &[Answer]) -> Vec<Said> {
    let file = file("{}", act).unwrap();
    talk(&file, input, answers)
}

fn talk(file: &[u8], input: Option<Input>, answers: &[Answer]) -> Vec<Said> {
    let order = Order {
        size: file.len(),
        input,
    };
    let mut from = serde_json::to_vec(&order).unwrap();
    from.push(b'\n');
    from.extend(file);
    for answer in answers {
        from.extend(serde_json::to_vec(answer).unwrap());
        from.push(b'\n');
    }
    let out = Out::default();
    run(Daemon {
        from: std::io::Cursor::new(from),
        to: out.clone(),
    })
    .unwrap();
    let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn runs_a_plugin() {
    let said = said(Act::Complete("{}"), Some(Input::default()), &[]);
    let ended = Said::Ended(Ended::Completed("{}".into()));
    assert_eq!(said, [Said::Ready, Said::Log("on it".into()), ended]);
}

#[test]
fn only_checks_a_plugin_without_an_input() {
    assert_eq!(said(Act::Loop, None, &[]), [Said::Ready]);
}

#[test]
fn asks_the_daemon_for_a_request() {
    let act = Act::Send {
        method: "POST",
        path: "/say",
        authorization: "Bearer ${TOKEN}",
        body: "hi",
    };
    let asked = Said::Fetch(Fetch {
        host: "api".into(),
        method: "POST".into(),
        path: "/say".into(),
        headers: vec![("Authorization".into(), "Bearer ${TOKEN}".into())],
        body: Some("hi".into()),
    });
    let answered = Ok(Response {
        status: 200,
        headers: vec![("X-Id".into(), "7".into())],
        body: r#"{"id":"7"}"#.into(),
    });
    let ended = Said::Ended(Ended::Completed(r#"{"id":"7"}"#.into()));
    let input = Some(Input::default());
    assert_eq!(
        said(act, input.clone(), &[answered]),
        [Said::Ready, asked.clone(), ended]
    );
    let ended = Said::Ended(Ended::Failed("not approved".into()));
    let refused = Err("not approved".into());
    assert_eq!(said(act, input, &[refused]), [Said::Ready, asked, ended]);
}

/// Why a plugin broke.
fn broke(said: &[Said]) -> &str {
    match said {
        [Said::Broke(why)] | [Said::Ready, Said::Broke(why)] => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn stops_a_plugin_that_takes_too_much_memory() {
    let said = said(Act::Grow, Some(Input::default()), &[]);
    assert!(broke(&said).contains("memory"), "{said:?}");
}

/// Make the parts that `wat` lists.
fn make(wat: &str) -> wasmtime::Result<()> {
    let text = format!("(component (core module $m {wat}) (core instance (instantiate $m)))");
    let engine = Engine::new(&Config::new())?;
    let mut store = Store::new(&engine, Limits::default());
    store.limiter(|limits| limits);
    let component = Component::new(&engine, wat::parse_str(text).unwrap())?;
    let made = Linker::new(&engine).instantiate(&mut store, &component);
    made.map(drop)
}

#[test]
fn counts_all_memories_and_tables() {
    // 64 MB each.
    let one = "(memory 1024)";
    make(one).unwrap();
    for wat in [one.repeat(3), "(table 9000000 funcref)".to_owned()] {
        let why = format!("{:#}", make(&wat).unwrap_err());
        assert!(why.contains("more memory"), "{why}");
    }
}

#[test]
fn refuses_a_file_that_is_no_plugin() {
    assert!(!broke(&talk(b"hello", None, &[])).is_empty());
    let empty = wat::parse_str("(component)").unwrap();
    assert!(broke(&talk(&empty, None, &[])).contains("run"));
    // Anything but the functions of the interface, such as WASI.
    let import = r#"(component (import "wasi:cli/exit@0.2.0" (instance (export "exit" (func)))))"#;
    let wasi = wat::parse_str(import).unwrap();
    assert!(broke(&talk(&wasi, None, &[])).contains("wasi:cli/exit"));
}

/// What stops the process before it reads the plugin reaches the daemon, which
/// does not read the standard error.
#[test]
fn a_failure_before_the_plugin_is_said() {
    let out = Out::default();
    let error =
        anyhow!("EINVAL: Invalid argument").context("cannot limit the memory of the process");
    refuse(out.clone(), &error).unwrap();
    let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    let said: Said = serde_json::from_str(text.trim_end()).unwrap();
    let why = "cannot limit the memory of the process: EINVAL: Invalid argument";
    assert_eq!(said, Said::Broke(why.into()));
}
