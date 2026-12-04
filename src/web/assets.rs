//! The page itself: the build of `web/` (see `make web`), compiled into the
//! binary. A binary built before the page was serves a short note instead.

use super::Web;
use axum::{
    Router,
    extract::Path,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use rust_embed::RustEmbed;
use std::borrow::Cow;

/// The files of `web/dist`. Release builds embed them; debug builds read
/// them from disk, so a rebuilt page shows without rebuilding the daemon.
#[derive(RustEmbed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Page;

/// Stands in for the per-request nonce in `index.html`.
const NONCE_SLOT: &str = "__CSP_NONCE__";

/// Shown when the binary was built without the page.
const NOT_BUILT: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<title>Amaru Light</title></head><body><h1>Amaru Light</h1>\
<p>The web page was not built into this binary. Run <code>make web</code>, then build \
the daemon again. The API under <code>/api</code> works.</p></body></html>";

/// Only the page's own files may load; nothing from other sites. Styles
/// also need the request's nonce: the page's dialogs add a `<style>`
/// element that carries it.
fn policy(nonce: &str) -> String {
    format!(
        "default-src 'self'; img-src 'self' data:; style-src 'self' 'nonce-{nonce}'; \
         script-src 'self'; font-src 'self'; connect-src 'self'; frame-ancestors 'none'; \
         base-uri 'none'; form-action 'self'"
    )
}

pub(super) fn routes() -> Router<Web> {
    Router::new()
        .route("/", get(|| async { index() }))
        .route("/index.html", get(|| async { index() }))
        .route("/{*path}", get(file))
}

/// A fresh random value for each page load.
fn nonce() -> String {
    let mut bytes = [0u8; 16];
    // Without randomness the page still loads; only its dialogs lose
    // their scroll lock style.
    if getrandom::fill(&mut bytes).is_err() {
        return String::from("unavailable");
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn index() -> Response {
    let nonce = nonce();
    let html = Page::get("index.html").map_or_else(
        || NOT_BUILT.to_owned(),
        |f| String::from_utf8_lossy(&f.data).replace(NONCE_SLOT, &nonce),
    );
    respond(
        "text/html; charset=utf-8",
        "no-cache",
        &policy(&nonce),
        html,
    )
}

async fn file(Path(path): Path<String>) -> Response {
    if path.starts_with("api/") {
        let error = serde_json::json!({ "error": format!("no endpoint /{path}") });
        return (StatusCode::NOT_FOUND, axum::Json(error)).into_response();
    }
    let Some(found) = Page::get(&path) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let mime = found.metadata.mimetype().to_owned();
    // Vite names the files under assets/ by their content: they never change.
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let body = match found.data {
        Cow::Borrowed(bytes) => axum::body::Body::from(bytes),
        Cow::Owned(bytes) => axum::body::Body::from(bytes),
    };
    respond(&mime, cache, &policy(&nonce()), body)
}

fn respond(mime: &str, cache: &'static str, policy: &str, body: impl IntoResponse) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    let value = |v: &str| HeaderValue::from_str(v).unwrap_or(HeaderValue::from_static(""));
    headers.insert(header::CONTENT_TYPE, value(mime));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(header::CONTENT_SECURITY_POLICY, value(policy));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}
