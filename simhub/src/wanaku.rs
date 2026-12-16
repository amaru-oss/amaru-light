//! A stand-in for the forward routes of Wanaku's management API, under
//! `/wanaku`, as Wanaku 0.3.1 answers them: the `{data, error}` envelope,
//! `409` for a forward that exists unless `replace=true`, `label.<key>`
//! preconditions on delete, and a discovery that fails for an address on
//! the host `unreachable.test`: a new forward is stored unavailable, and a
//! replacement answers `502` and changes nothing. It needs no token, as
//! Wanaku's management API has no authentication.

use crate::{Hub, api::Req};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

type Answer = (StatusCode, Value);

/// Why the discovery of a forward on `unreachable.test` fails.
const REFUSED: &str = "discovery failed: connection refused";

fn ok(data: Value) -> Answer {
    let mut body = serde_json::Map::new();
    body.insert("data".into(), data);
    body.insert("error".into(), Value::Null);
    (StatusCode::OK, Value::Object(body))
}

fn error(status: StatusCode, message: &str) -> Answer {
    (status, json!({ "data": null, "error": message }))
}

/// The answer for a Wanaku route, or `None` for a call simhub does not know.
pub fn dispatch(hub: &Hub, req: &Req) -> Option<Answer> {
    let segs: Vec<&str> = req.segs.iter().map(String::as_str).collect();
    match (&req.method, segs.as_slice()) {
        (&Method::GET, ["wanaku", "healthz"]) => Some(ok(json!("ok"))),
        (&Method::GET, ["wanaku", "api", "v1", "forwards"]) => {
            let all: Vec<Value> = hub.lock().forwards.values().cloned().collect();
            Some(ok(json!(all)))
        }
        (&Method::GET, ["wanaku", "api", "v1", "forwards", name]) => {
            Some(match hub.lock().forwards.get(*name) {
                Some(f) => ok(f.clone()),
                None => error(StatusCode::NOT_FOUND, "forward not found"),
            })
        }
        (&Method::POST, ["wanaku", "api", "v1", "forwards"]) => Some(create(hub, req)),
        (&Method::DELETE, ["wanaku", "api", "v1", "forwards", name]) => {
            Some(delete(hub, req, name))
        }
        _ => None,
    }
}

fn valid_namespace(ns: &str) -> bool {
    (1..=63).contains(&ns.len())
        && ns
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !ns.starts_with('-')
        && !ns.ends_with('-')
}

/// The name, namespace and address of a forward to create, or why not.
fn checked(body: &Value) -> Result<(&str, &str, &str), Answer> {
    let Some(name) = body["name"].as_str().filter(|n| !n.is_empty()) else {
        return Err(error(StatusCode::BAD_REQUEST, "name is required"));
    };
    let namespace = body["namespace"].as_str().unwrap_or("default");
    if !valid_namespace(namespace) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid namespace"));
    }
    let address = body["address"].as_str().unwrap_or_default();
    if !address.starts_with("http://") && !address.starts_with("https://") {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "address must be an http(s) URL",
        ));
    }
    Ok((name, namespace, address))
}

/// A forward as stored, from the request's fields.
fn stored(body: &Value, (name, namespace, address): (&str, &str, &str), discovered: bool) -> Value {
    let mut forward = json!({
        "name": name,
        "address": address,
        "namespace": namespace,
        "labels": body.get("labels").cloned().unwrap_or_else(|| json!({})),
        "available": discovered,
    });
    if !discovered {
        forward["statusMessage"] = json!(REFUSED);
    }
    forward
}

fn create(hub: &Hub, req: &Req) -> Answer {
    let fields = match checked(&req.body) {
        Ok(fields) => fields,
        Err(answer) => return answer,
    };
    let (name, _, address) = fields;
    let replace = req.query.get("replace").is_some_and(|v| v == "true");
    let mut state = hub.lock();
    if state.forwards.contains_key(name) && !replace {
        return error(
            StatusCode::CONFLICT,
            &format!("forward {name} already exists"),
        );
    }
    let discovered = !address.contains("://unreachable.test");
    if replace && !discovered {
        return error(StatusCode::BAD_GATEWAY, REFUSED);
    }
    let forward = stored(&req.body, fields, discovered);
    state.forwards.insert(name.to_owned(), forward.clone());
    let mut data = json!({ "forward": forward });
    for count in [
        "tools_discovered",
        "resources_discovered",
        "prompts_discovered",
    ] {
        data[count] = json!(0);
    }
    ok(data)
}

fn delete(hub: &Hub, req: &Req, name: &str) -> Answer {
    let mut state = hub.lock();
    let Some(forward) = state.forwards.get(name) else {
        return error(StatusCode::NOT_FOUND, "forward not found");
    };
    let holds = req
        .query
        .iter()
        .filter_map(|(k, v)| Some((k.strip_prefix("label.")?, v)))
        .all(|(k, v)| forward["labels"][k].as_str() == Some(v.as_str()));
    if !holds {
        return error(
            StatusCode::CONFLICT,
            &format!("forward {name} label precondition failed"),
        );
    }
    state.forwards.remove(name);
    ok(json!({ "deleted": name }))
}
