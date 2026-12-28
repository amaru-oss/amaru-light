//! A small plugin for tests, written as WebAssembly text: it does one thing
//! and ends with it. A plugin built from JavaScript is a thousand times as
//! large, and a debug build takes long to compile it.

use crate::manifest::SECTION;
use anyhow::Result;

/// What the plugin does.
#[derive(Clone, Copy, Debug)]
pub enum Act<'a> {
    /// Log a line and complete with these outputs, a JSON object.
    Complete(&'a str),
    /// Fail and say this.
    Fail(&'a str),
    /// Send one request to the host `api`, with the header `Authorization`,
    /// and complete with the body of the answer as its outputs. Without an
    /// answer it fails and says why.
    Send {
        method: &'a str,
        path: &'a str,
        authorization: &'a str,
        body: &'a str,
    },
    /// Never end.
    Loop,
    /// Take all the memory there is.
    Grow,
}

const TYPES: &str = r#"
(component
  (type $host-type (instance
    (type $h (record (field "name" string) (field "value" string)))
    (export "header" (type $header (eq $h)))
    (type $headers (list $header))
    (type $body (option string))
    (type $q (record (field "host" string) (field "method" string) (field "path" string)
                     (field "headers" $headers) (field "body" $body)))
    (export "request" (type $request (eq $q)))
    (type $p (record (field "status" u16) (field "headers" $headers) (field "body" string)))
    (export "response" (type $response (eq $p)))
    (export "log" (func (param "message" string)))
    (type $answer (result $response (error string)))
    (export "fetch" (func (param "request" $request) (result $answer)))))
  (import "amaru:plugin/host@0.1.0" (instance $host (type $host-type)))
  (type $types-type (instance
    (type $pull (option string))
    (type $t (record (field "repo" string) (field "number" string) (field "title" string)
                     (field "url" string) (field "pull-request" $pull)))
    (export "ticket" (type $ticket (eq $t)))
    (type $i (record (field "ticket" $ticket) (field "config" string)))
    (export "input" (type $input (eq $i)))
    (type $o (variant (case "completed" string) (case "failed" string) (case "blocked" string)))
    (export "outcome" (type $outcome (eq $o)))))
  (import "amaru:plugin/types@0.1.0" (instance $types (type $types-type)))
  (alias export $types "input" (type $input-type))
  (import "input" (type $input (eq $input-type)))
  (alias export $types "outcome" (type $outcome-type))
  (import "outcome" (type $outcome (eq $outcome-type)))
  (core module $libc
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const 32768))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (local $at i32)
      (local.set $at (i32.and (i32.add (global.get $next) (i32.const 7)) (i32.const -8)))
      (global.set $next (i32.add (local.get $at) (local.get 3)))
      (local.get $at)))
  (core instance $libc (instantiate $libc))
  (core func $log (canon lower (func $host "log") (memory (core memory $libc "memory"))))
  (core func $fetch (canon lower (func $host "fetch") (memory (core memory $libc "memory"))
    (realloc (core func $libc "realloc"))))
  (core module $main
    (import "libc" "memory" (memory 1))
    (import "host" "log" (func $log (param i32 i32)))
    (import "host" "fetch"
      (func $fetch (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
"#;

const END: &str = r#")
  (core instance $main (instantiate $main
    (with "libc" (instance $libc))
    (with "host" (instance (export "log" (func $log)) (export "fetch" (func $fetch))))))
  (func (export "run") (param "input" $input) (result $outcome)
    (canon lift (core func $main "run") (memory (core memory $libc "memory"))
      (realloc (core func $libc "realloc")))))
"#;

/// The texts of the module, one after the other in its memory.
#[derive(Default)]
struct Texts {
    data: String,
    next: usize,
}

impl Texts {
    /// Put `text` in memory; its place and length as the module pushes them.
    fn put(&mut self, text: &str) -> String {
        let at = 256 + self.next;
        let bytes: String = text.bytes().map(|b| format!("\\{b:02x}")).collect();
        self.data
            .push_str(&format!("(data (i32.const {at}) \"{bytes}\")\n"));
        self.next += text.len();
        format!("(i32.const {at}) (i32.const {})", text.len())
    }
}

/// Write how the step ends at 0, where `run` says it is.
fn end(case: u8, text: &str) -> String {
    format!(
        "(i32.store8 (i32.const 0) (i32.const {case}))
         (i64.store (i32.const 4) (call $pair {text}))"
    )
}

/// Two numbers as the 64 bits that hold them next to each other in memory.
const PAIR: &str = "
    (func $pair (param i32 i32) (result i64)
      (i64.or (i64.extend_i32_u (local.get 0))
              (i64.shl (i64.extend_i32_u (local.get 1)) (i64.const 32))))";

/// Send the request; its answer goes to 32. The headers are at 16.
fn send(texts: &mut Texts, [method, path, authorization, body]: [&str; 4]) -> String {
    let (host, method, path) = (texts.put("api"), texts.put(method), texts.put(path));
    let (name, value) = (texts.put("Authorization"), texts.put(authorization));
    let body = texts.put(body);
    format!(
        "(i64.store (i32.const 16) (call $pair {name}))
         (i64.store (i32.const 24) (call $pair {value}))
         (call $fetch {host} {method} {path} (i32.const 16) (i32.const 1)
               (i32.const 1) {body} (i32.const 32))
         (if (i32.load8_u (i32.const 32))
           (then {failed})
           (else {completed}))",
        failed = end(1, "(i32.load (i32.const 36)) (i32.load (i32.const 40))"),
        completed = end(0, "(i32.load (i32.const 48)) (i32.load (i32.const 52))"),
    )
}

fn code(texts: &mut Texts, act: Act<'_>) -> String {
    match act {
        Act::Complete(outputs) => {
            let line = texts.put("on it");
            format!("(call $log {line}) {}", end(0, &texts.put(outputs)))
        }
        Act::Fail(why) => end(1, &texts.put(why)),
        Act::Send {
            method,
            path,
            authorization,
            body,
        } => send(texts, [method, path, authorization, body]),
        Act::Loop => "(loop $on (br $on))".to_owned(),
        Act::Grow => "(loop $on (drop (memory.grow (i32.const 100))) (br $on))".to_owned(),
    }
}

/// `file` with one more custom section.
#[must_use]
pub fn with_section(mut file: Vec<u8>, name: &str, data: &[u8]) -> Vec<u8> {
    let mut content = size(name.len());
    content.extend(name.as_bytes());
    content.extend(data);
    file.push(0);
    file.extend(size(content.len()));
    file.extend(content);
    file
}

/// A length as WebAssembly writes it (LEB128).
fn size(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let low = u8::try_from(n & 0x7f).unwrap_or_default();
        n >>= 7;
        out.push(if n == 0 { low } else { low | 0x80 });
        if n == 0 {
            return out;
        }
    }
}

/// A plugin file with `manifest`, a JSON document, that does `act`.
pub fn file(manifest: &str, act: Act<'_>) -> Result<Vec<u8>> {
    let mut texts = Texts::default();
    let code = code(&mut texts, act);
    let params = "i32 ".repeat(13);
    let text = format!(
        "{TYPES}{PAIR}
         (func (export \"run\") (param {params}) (result i32) {code} (i32.const 0))
         {}{END}",
        texts.data
    );
    let component = wat::parse_str(text)?;
    Ok(with_section(component, SECTION, manifest.as_bytes()))
}
