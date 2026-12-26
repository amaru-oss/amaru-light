//! `GET /api/live`: the stream of change notices the page follows instead of
//! polling, as Server-Sent Events. Each event is one `Notice` as JSON; the
//! data itself stays with the other endpoints. The first event, `hello`,
//! tells the page that the stream gets through to it.

use super::{Web, api::ApiError};
use crate::{
    changes::Reader,
    db::Store,
    scheduler::{log, log_err},
};
use axum::{
    Router,
    extract::State,
    http::HeaderMap,
    response::{
        IntoResponse,
        sse::{Event, KeepAlive, Sse},
    },
    routing::get,
};
use futures_util::stream::{self, Stream, StreamExt};
use std::{convert::Infallible, sync::Arc, time::Duration};
use tokio::sync::watch;

/// How often a quiet stream carries a comment, so that the page and the
/// proxies between know it is alive. The page gives up on a stream that is
/// silent for twice as long (`SILENCE_MS` in `web/src/lib/api/live.ts`).
const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// How often to look for changes the command line made, which writes to the
/// database from a process of its own.
const LOOK: Duration = Duration::from_millis(500);

pub(super) fn routes() -> Router<Web> {
    Router::new().route("/api/live", get(live))
}

/// The notices after the one `Last-Event-ID` names, as they come.
async fn live(State(web): State<Web>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let store = &web.svc.store;
    // Nobody looked while no page was connected.
    store.tell_others_changes()?;
    let last = headers.get("last-event-id").and_then(|v| v.to_str().ok());
    let sse = Sse::new(events(store.changes().read(last)))
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE));
    // nginx would hold the notices back to fill its buffer.
    Ok(([("x-accel-buffering", "no")], sse))
}

fn events(reader: Reader) -> impl Stream<Item = Result<Event, Infallible>> {
    let hello = Event::default().event("hello").id(reader.id()).data("{}");
    let notices = stream::unfold(reader, |mut reader| async {
        let notice = reader.next().await?;
        match Event::default().json_data(&notice) {
            Ok(event) => Some((event.id(reader.id()), reader)),
            Err(e) => {
                // The page connects again and gets what follows.
                log(&format!("web: cannot send a change notice: {e}"));
                None
            }
        }
    });
    stream::once(async { hello }).chain(notices).map(Ok)
}

/// Tell the connected pages what the command line changes, until `stop`.
pub(super) async fn follow_others(store: Arc<Store>, mut stop: watch::Receiver<bool>) {
    let mut look = tokio::time::interval(LOOK);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            // A dropped sender also ends it.
            _ = stop.wait_for(|s| *s) => return,
            _ = look.tick() => {}
        }
        if store.changes().watched() {
            log_err(
                store.tell_others_changes(),
                "web: cannot look for changes of the command line",
            );
        }
    }
}
