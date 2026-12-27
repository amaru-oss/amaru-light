//! The HTTP API, `openapi/runtime.yaml` of the contracts.
//!
//! `operations` is the table of what is served, and `tests` compares it with
//! the contract. A request reaches its handler checked: `Body` against its
//! schema, `Page` and `Revision` against the limits of the contract.

mod answer;
mod operations;
mod request;

use crate::domain::Health;
use amaru_contracts::Schemas;
use axum::{
    Router,
    extract::{Request, State},
    middleware::{self, Next},
    response::Response,
};
use operations::Operation;
use std::sync::Arc;

pub use answer::{Failure, stored};
pub use request::{Body, Page, Revision};

/// Asks for the health of this moment.
pub type HealthSource = Arc<dyn Fn() -> Health + Send + Sync>;

/// Gets the errors that a caller is not told: the operation, and what happened.
pub type Reporter = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// What the operations need.
pub struct Api {
    pub schemas: Schemas,
    pub health: HealthSource,
    pub report: Reporter,
}

pub fn router(api: Api) -> Router {
    serve(Arc::new(api), operations::all())
}

fn serve(api: Arc<Api>, operations: Vec<Operation>) -> Router {
    let routes = operations.into_iter().fold(Router::new(), |all, o| {
        let state = (Arc::clone(&api), o.id);
        let handler = o
            .handler
            .layer(middleware::from_fn_with_state(state, report));
        all.route(&format!("/v1{}", o.path), handler)
    });
    routes
        .fallback(nothing)
        .method_not_allowed_fallback(nothing)
        .with_state(api)
}

/// The answer where there is no operation.
async fn nothing(request: Request) -> Failure {
    let (method, path) = (request.method(), request.uri().path());
    Failure::NotFound(format!("this Amaru Runtime does not serve {method} {path}"))
}

/// Report what went wrong inside: the answer says only that something did.
async fn report(
    State((api, operation)): State<(Arc<Api>, &'static str)>,
    request: Request,
    next: Next,
) -> Response {
    let answer = next.run(request).await;
    if let Some(cause) = answer.extensions().get::<answer::Cause>() {
        (api.report)(operation, &cause.0);
    }
    answer
}

#[cfg(test)]
mod tests;
