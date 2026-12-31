//! A stand-in for the routes of Wanaku's management API that Amaru uses,
//! under `/wanaku`, as Wanaku 0.3.1 and the 0.4.0 early-access build answer
//! them: the `{data, error}` envelope, `409` for a forward that exists unless
//! `replace=true`, `label.<key>` preconditions on delete, names in a path
//! compared as they were sent, without decoding them, and a discovery that fails for an
//! address on the host `unreachable.test` or one that is
//! [down](crate::Simhub::set_down): a new forward is stored unavailable, a
//! replacement answers `502` and changes nothing, and a refresh keeps the
//! entries and says that the forward is not available. A discovery that
//! succeeds replaces the forward's entries, and one that was turned off stays
//! off. It needs no token, as Wanaku's management API has no authentication.

use crate::{Hub, api::Req, model::State};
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
        (method, ["wanaku", "api", "v1", "forwards", rest @ ..]) => {
            forwards(hub, req, method, rest)
        }
        (&Method::GET, ["wanaku", "api", "v1", "namespaces"]) => {
            Some(ok(json!([{ "name": "default" }, { "name": "staging" }])))
        }
        (
            method,
            [
                "wanaku",
                "api",
                "v1",
                kind @ ("tools" | "resources" | "prompts"),
                rest @ ..,
            ],
        ) => entries(hub, req, method, (kind, rest)),
        _ => None,
    }
}

fn forwards(hub: &Hub, req: &Req, method: &Method, rest: &[&str]) -> Option<Answer> {
    match (method, rest) {
        (&Method::GET, []) => {
            let all: Vec<Value> = hub.lock().forwards.values().cloned().collect();
            Some(ok(json!(all)))
        }
        (&Method::GET, [name]) => Some(match hub.lock().forwards.get(*name) {
            Some(f) => ok(f.clone()),
            None => error(StatusCode::NOT_FOUND, "forward not found"),
        }),
        (&Method::POST, []) => Some(create(hub, req)),
        (&Method::DELETE, [name]) => Some(delete(hub, req, name)),
        (&Method::POST, [name, "refreshes"]) => Some(refresh(&mut hub.lock(), name)),
        _ => None,
    }
}

/// The entries of `kind`, or one to turn on or off.
fn entries(hub: &Hub, req: &Req, method: &Method, (kind, rest): (&str, &[&str])) -> Option<Answer> {
    match (method, rest) {
        (&Method::GET, []) => {
            let state = hub.lock();
            let all = state.wanaku_entries.iter().filter(|(k, _)| k == kind);
            Some(ok(all.map(|(_, e)| e.clone()).collect()))
        }
        (&Method::PUT, [name @ .., to @ ("enable" | "disable")]) => {
            Some(switch(hub, req, kind, (&name.join("/"), *to == "enable")))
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
    let exists = state.forwards.contains_key(name);
    if exists && !replace {
        return error(
            StatusCode::CONFLICT,
            &format!("forward {name} already exists"),
        );
    }
    let discovered = answers(&state, address);
    if exists && !discovered {
        return error(StatusCode::BAD_GATEWAY, REFUSED);
    }
    let forward = stored(&req.body, fields, discovered);
    state.forwards.insert(name.to_owned(), forward.clone());
    if discovered {
        publish(&mut state, name);
    }
    let mut data = json!({ "forward": forward });
    for kind in ["tools", "resources", "prompts"] {
        data[format!("{kind}_discovered")] = json!(0);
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
    state
        .wanaku_entries
        .retain(|(_, e)| e["forwardId"] != *name);
    ok(json!({ "deleted": name }))
}

/// Whether the server at `address` answers a discovery.
fn answers(state: &State, address: &str) -> bool {
    !address.contains("://unreachable.test") && !state.wanaku_down.contains(address)
}

/// Replace the entries of a forward with what its server offers.
fn publish(state: &mut State, name: &str) {
    let forward = state.forwards[name].clone();
    let owned = |e: &Value| e["forwardId"] == *name;
    let off: Vec<(String, Value)> = state
        .wanaku_entries
        .iter()
        .filter(|(_, e)| owned(e) && e["enabled"] == false)
        .map(|(k, e)| (k.clone(), e["name"].clone()))
        .collect();
    state.wanaku_entries.retain(|(_, e)| !owned(e));
    let address = forward["address"].as_str().unwrap_or_default();
    for (kind, mut entry) in state
        .wanaku_offers
        .get(address)
        .cloned()
        .unwrap_or_default()
    {
        entry["enabled"] = json!(!off.contains(&(kind.clone(), entry["name"].clone())));
        entry["namespace"] = forward["namespace"].clone();
        entry["forwardId"] = json!(name);
        state.wanaku_entries.push((kind, entry));
    }
}

fn refresh(state: &mut State, name: &str) -> Answer {
    let Some(forward) = state.forwards.get(name) else {
        return error(StatusCode::NOT_FOUND, "forward not found");
    };
    let address = forward["address"].as_str().unwrap_or_default().to_owned();
    let discovered = answers(state, &address);
    if let Some(forward) = state.forwards.get_mut(name) {
        forward["available"] = json!(discovered);
        forward["statusMessage"] = if discovered {
            Value::Null
        } else {
            json!(REFUSED)
        };
    }
    if discovered {
        publish(state, name);
    }
    ok(json!({ "refreshed": name }))
}

fn switch(hub: &Hub, req: &Req, kind: &str, (name, enabled): (&str, bool)) -> Answer {
    let namespace = req.query.get("namespace").map_or("default", String::as_str);
    let mut state = hub.lock();
    let found = state
        .wanaku_entries
        .iter_mut()
        .find(|(k, e)| k == kind && e["name"] == *name && e["namespace"] == *namespace);
    match found {
        Some((_, entry)) => {
            entry["enabled"] = json!(enabled);
            ok(entry.clone())
        }
        None => error(StatusCode::NOT_FOUND, "entry not found"),
    }
}
