//! SSE event stream: `GET /api/events/stream` pushes real-time updates to
//! connected UI clients so they do not have to poll.

use axum::{
    Router,
    extract::State,
    response::{
        Sse,
        sse::{Event, KeepAlive},
    },
    routing::get,
};
use serde::Serialize;
use std::convert::Infallible;
use tokio_stream::{StreamExt, wrappers::BroadcastStream};

use super::Web;

/// An event pushed to every connected SSE client.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SseEvent {
    Signal {
        signal: String,
        repo: String,
        number: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        rule: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    PrState {
        repo: String,
        number: u64,
        ci_status: String,
        approvals: u32,
    },
    Ticket {
        ticket_id: i64,
        repo: String,
        number: u64,
        from: String,
        to: String,
    },
    Session {
        ticket_id: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        runtime: Option<String>,
        event: String,
    },
}

impl SseEvent {
    pub(crate) const fn event_type(&self) -> &'static str {
        match self {
            Self::Signal { .. } => "signal",
            Self::PrState { .. } => "pr_state",
            Self::Ticket { .. } => "ticket",
            Self::Session { .. } => "session",
        }
    }
}

pub(super) fn routes() -> Router<Web> {
    Router::new().route("/api/events/stream", get(stream))
}

async fn stream(
    State(web): State<Web>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = web.events.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|result| match result {
        Ok(event) => {
            let data = serde_json::to_string(&event).unwrap_or_default();
            Some(Ok(Event::default().event(event.event_type()).data(data)))
        }
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}
