//! The HTTP API, `openapi/runtime.yaml` of the contracts.
//!
//! `operations` is the table of what is served, and `tests` compares it with
//! the contract. A request reaches its handler checked: `Body` against its
//! schema, `Page` and `Revision` against the limits of the contract. Before that
//! `gate` found out who sent it.

mod access;
mod accounts;
mod answer;
mod auth;
mod changes;
mod diagnostics;
mod drivers;
mod executions;
mod gate;
mod operations;
mod profiles;
mod progress;
mod projects;
mod request;
mod resources;
mod roles;
mod secrets;
mod settings;
mod setup;
mod workflows;

use crate::domain::{
    Accounts, AgentDrivers, Executions, Forge, Health, KeepsAnswers, KeepsSecrets, KeepsSetup,
    Machine, Operations, Operators, Profiles, Projects, Refusal, Resources, Roles, Workflows,
};
use amaru_contracts::Schemas;
use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderValue, header::CACHE_CONTROL},
    middleware::{Next, from_fn_with_state, map_response},
    response::Response,
};
use operations::Operation;
use std::{pin::Pin, sync::Arc};

pub use access::Checked;
pub use answer::{Failure, stored};
pub use auth::Tries;
pub use changes::Changes;
pub use diagnostics::look;
pub use request::{Body, Id, Page, Revision};
pub use settings::Resolved;

/// Asks for the health of this moment.
pub type HealthSource = Arc<dyn Fn() -> Health + Send + Sync>;

/// Gets the errors that a caller is not told: the operation, and what happened.
pub type Reporter = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Whether a command is there to start, with this `PATH` or that of Runtime.
pub type HasCommand = Arc<dyn Fn(&str, Option<&str>) -> bool + Send + Sync>;

/// Ends when Runtime is asked to stop.
pub type Stopped = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// What the operations need.
pub struct Api {
    pub schemas: Schemas,
    pub health: HealthSource,
    pub report: Reporter,
    pub operators: Arc<dyn Operators>,
    pub secrets: Arc<dyn KeepsSecrets>,
    pub setup: Arc<dyn KeepsSetup>,
    pub projects: Arc<dyn Projects>,
    pub workflows: Arc<dyn Workflows>,
    pub resources: Arc<dyn Resources>,
    pub roles: Arc<dyn Roles>,
    pub drivers: Arc<dyn AgentDrivers>,
    pub accounts: Arc<dyn Accounts>,
    pub profiles: Arc<dyn Profiles>,
    pub operations: Arc<dyn Operations>,
    pub executions: Arc<dyn Executions>,
    pub has_command: HasCommand,
    pub machine: Arc<dyn Machine>,
    pub forge: Arc<dyn Forge>,
    pub answers: Arc<dyn KeepsAnswers>,
    pub checked: Checked,
    pub stopped: Stopped,
    /// The names that Runtime is reached by, besides `localhost` and addresses.
    pub names: Vec<String>,
    pub tries: Tries,
    pub changes: Changes,
}

impl Api {
    /// Do what can wait a long time for others. A stop does not wait for that.
    async fn until_stopped<T>(
        &self,
        work: impl Future<Output = Result<T, Refusal>>,
    ) -> Result<T, Refusal> {
        tokio::select! {
            done = work => done,
            () = (self.stopped)() => Err(Refusal::Failed("Runtime is stopping".into())),
        }
    }
}

pub fn router(api: Api) -> Router {
    serve(Arc::new(api), operations::all())
}

fn serve(api: Arc<Api>, operations: Vec<Operation>) -> Router {
    let routes = operations.into_iter().fold(Router::new(), |all, o| {
        let state = (Arc::clone(&api), o.id);
        let mut handler = o.handler;
        if !o.open {
            handler = handler.layer(from_fn_with_state(state.clone(), gate::guard));
        }
        let handler = handler.layer(from_fn_with_state(state, report));
        all.route(&format!("/v1{}", o.path), handler)
    });
    routes
        .fallback(gate::nothing)
        .method_not_allowed_fallback(gate::nothing)
        .layer(from_fn_with_state(Arc::clone(&api), gate::place))
        .layer(map_response(no_store))
        .with_state(api)
}

/// No answer is for a cache: most are only for who asked.
async fn no_store(mut answer: Response) -> Response {
    let headers = answer.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

/// Report what went wrong inside: the answer says only that something did.
async fn report(
    State((api, operation)): State<(Arc<Api>, &'static str)>,
    request: Request,
    next: Next,
) -> Response {
    let mut answer = next.run(request).await;
    tell(&api, operation, &mut answer);
    answer
}

/// Report the cause of `answer`, once: it is taken out.
fn tell(api: &Api, operation: &str, answer: &mut Response) {
    if let Some(cause) = answer.extensions_mut().remove::<answer::Cause>() {
        (api.report)(operation, &cause.0);
    }
}

#[cfg(test)]
mod tests;
