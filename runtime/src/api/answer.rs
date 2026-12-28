//! What the API answers when it did not do a request: `Error.json`, with a
//! status for each code.

use super::request::invalid;
use crate::domain::{Named, ProfileUse, Refusal};
use amaru_contracts::{
    Problems,
    types::{Error, ErrorCode, ErrorError},
};
use axum::{
    Json,
    http::{
        StatusCode,
        header::{CONTENT_TYPE, WWW_AUTHENTICATE},
    },
    response::{IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

/// Why a request got no result.
#[derive(Debug)]
pub enum Failure {
    /// The request is not one of the contract: the reason, and what is wrong
    /// where in it, by the ids of the contract's fixtures.
    Invalid(String, Problems),
    /// Nobody that Runtime knows.
    Unauthorized,
    Forbidden(String),
    /// The request came through another name, or from a page of another origin.
    ForbiddenOrigin(String),
    RateLimited,
    NotFound(String),
    Refused(Refusal),
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

pub(super) fn broken(error: serde_json::Error) -> Refusal {
    Refusal::Failed(Box::new(error))
}

pub(super) fn text(value: &impl Serialize) -> Result<String, Refusal> {
    serde_json::to_string(value).map_err(broken)
}

/// `document` as a type of the contract.
pub(super) fn typed<T: DeserializeOwned>(document: Value) -> Result<T, Refusal> {
    serde_json::from_value(document).map_err(broken)
}

/// What went wrong inside, next to an answer that does not say it.
#[derive(Clone, Debug)]
pub struct Cause(pub String);

/// The answer of a command, as it was stored: again the same bytes.
pub fn stored(status: StatusCode, answer: String) -> Response {
    (status, [(CONTENT_TYPE, "application/json")], answer).into_response()
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        match self {
            Self::Invalid(message, problems) => error(
                ErrorCode::InvalidRequest,
                &message,
                json!({ "problems": problems }),
            ),
            Self::Unauthorized => {
                let message = "sign in with a code of `amaru-runtime sign-in`, or send a token";
                let answer = error(ErrorCode::Unauthorized, message, json!({}));
                ([(WWW_AUTHENTICATE, "Bearer")], answer).into_response()
            }
            Self::Forbidden(message) => error(ErrorCode::Forbidden, &message, json!({})),
            Self::ForbiddenOrigin(message) => {
                error(ErrorCode::ForbiddenOrigin, &message, json!({}))
            }
            Self::RateLimited => {
                let message = "too many wrong codes: wait a minute";
                error(ErrorCode::RateLimited, message, json!({}))
            }
            Self::NotFound(message) => error(ErrorCode::NotFound, &message, json!({})),
            Self::Refused(refusal) => refused(refusal),
        }
    }
}

/// Where in a request it names another record.
fn place(named: Named) -> String {
    match named {
        Named::Project => "/projectId".to_owned(),
        Named::Copied => "/copyFrom".to_owned(),
        Named::Source => "/source".to_owned(),
        Named::Resource(at) => format!("/resourceIds/{at}"),
        Named::Driver => "/driverId".to_owned(),
        Named::Role => "/roleId".to_owned(),
        Named::Account => "/accountId".to_owned(),
        Named::Chosen(at) => format!("/resources/{at}/id"),
        Named::ChosenFor(at) => format!("/resources/{at}/projectId"),
        Named::OnlyProject(at) => format!("/projectIds/{at}"),
        Named::Profile(place) => profile(place),
        Named::Row(row) => format!("/items/{row}/workflowId"),
    }
}

/// Where the settings of a project name a profile.
fn profile(place: ProfileUse) -> String {
    match place {
        ProfileUse::Default => "/settings/defaultProfileId".to_owned(),
        ProfileUse::Reviewer => "/settings/review/reviewerProfileId".to_owned(),
        ProfileUse::Triage => "/settings/effort/triageProfileId".to_owned(),
        ProfileUse::Effort(at) => format!("/settings/effort/profiles/{at}/profileId"),
        ProfileUse::PullRequest(at) => {
            format!("/settings/pullRequestReview/reviewerProfileIds/{at}")
        }
    }
}

fn refused(refusal: Refusal) -> Response {
    match refusal {
        Refusal::NotFound => error(ErrorCode::NotFound, "there is no such record", json!({})),
        Refusal::KeyReused => error(
            ErrorCode::Conflict,
            "this idempotencyKey was used for another request",
            json!({}),
        ),
        Refusal::Conflict(why) => error(ErrorCode::Conflict, why, json!({})),
        Refusal::Unfit(named, why) => {
            invalid(why, &format!("condition@{}", place(named))).into_response()
        }
        Refusal::Changed { current } => error(
            ErrorCode::Conflict,
            "someone changed this since you read it: read it again",
            json!({ "currentRevision": current }),
        ),
        Refusal::Failed(cause) => {
            let message = "Amaru Runtime failed to do this; its log says why";
            let mut answer = error(ErrorCode::Internal, message, json!({}));
            answer.extensions_mut().insert(Cause(whole(&*cause)));
            answer
        }
    }
}

/// An error with the errors that caused it.
fn whole(error: &(dyn std::error::Error + 'static)) -> String {
    let all = std::iter::successors(Some(error), |e| e.source());
    all.map(ToString::to_string).collect::<Vec<_>>().join(": ")
}

fn error(code: ErrorCode, message: &str, details: Value) -> Response {
    let details: Map<String, Value> = match details {
        Value::Object(details) => details,
        _ => Map::new(),
    };
    let body = Error {
        error: ErrorError {
            code,
            message: message.to_owned(),
            details: (!details.is_empty()).then(|| details.into()),
        },
    };
    (status(code), Json(body)).into_response()
}

/// The statuses that `runtime.yaml` gives the codes.
pub(super) const fn status(code: ErrorCode) -> StatusCode {
    match code {
        ErrorCode::InvalidRequest => StatusCode::BAD_REQUEST,
        ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
        ErrorCode::Forbidden | ErrorCode::ForbiddenOrigin => StatusCode::FORBIDDEN,
        ErrorCode::NotFound => StatusCode::NOT_FOUND,
        ErrorCode::Conflict => StatusCode::CONFLICT,
        ErrorCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
        ErrorCode::ProviderUnavailable => StatusCode::UNPROCESSABLE_ENTITY,
        // Runtime does not answer with the last two: the contract gives them
        // no status.
        ErrorCode::Internal | ErrorCode::ProtocolMismatch | ErrorCode::NeedsGrant => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}
