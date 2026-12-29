//! Secrets. No operation answers with a value.

use super::{Api, Body, Failure, auth::time, request::invalid};
use crate::domain::{Refusal, SecretInfo, SecretName, SecretValue};
use amaru_contracts::types::{RuntimeSecret, RuntimeSecretList, RuntimeSetSecret};
use axum::{
    Json,
    extract::{Path, State, rejection::PathRejection},
    http::StatusCode,
};
use std::sync::Arc;

fn shown(secret: &SecretInfo) -> RuntimeSecret {
    RuntimeSecret {
        name: secret.name.to_string(),
        updated_at: time(secret.updated_at),
        // Runtime takes no secret from its environment.
        from_environment: false,
    }
}

/// The name in the path, which can also be no text at all.
type Named = Result<Path<String>, PathRejection>;

fn name(path: Named) -> Result<SecretName, Failure> {
    let name = path.ok().and_then(|Path(name)| SecretName::new(&name));
    name.ok_or_else(|| {
        let message = "the name of a secret is that of an environment variable";
        invalid(message, "secretName")
    })
}

pub async fn list(State(api): State<Arc<Api>>) -> Result<Json<RuntimeSecretList>, Failure> {
    let secrets = api.secrets.list().await?;
    Ok(Json(RuntimeSecretList {
        items: secrets.iter().map(shown).collect(),
        next_cursor: None,
    }))
}

pub async fn set(
    State(api): State<Arc<Api>>,
    path: Named,
    body: Body<RuntimeSetSecret>,
) -> Result<Json<RuntimeSecret>, Failure> {
    let name = name(path)?;
    let value = SecretValue::new(body.value.value);
    let value =
        value.ok_or_else(|| invalid("the value is empty or too long", "maxLength@/value"))?;
    let set = api.secrets.set(&name, &value).await?;
    api.checked.forget_all();
    Ok(Json(shown(&set)))
}

pub async fn delete(State(api): State<Arc<Api>>, path: Named) -> Result<StatusCode, Failure> {
    if api.secrets.delete(&name(path)?).await? {
        api.checked.forget_all();
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Refusal::NotFound.into())
    }
}
