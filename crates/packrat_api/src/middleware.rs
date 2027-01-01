use axum::Json;
use axum::body::Body;
use axum::extract::Request;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use packrat_application::authenticate_access_token;
use packrat_domain::aggregates::user_session::TokenHash;
use packrat_domain::user::UserId;

use crate::dto::ErrorBody;
use crate::error::internal_error;
use crate::state::AppState;

#[derive(Clone, Debug)]
pub struct AuthSession {
    pub user_id: UserId,
    pub token_hash: TokenHash,
}

fn parse_bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let rest = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))?;
    let token = rest.trim();
    if token.is_empty() {
        return None;
    }
    Some(token.to_string())
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(ErrorBody::message(
            "missing or invalid Authorization: Bearer <token>".to_string(),
        )),
    )
        .into_response()
}

pub async fn require_session(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let Some(raw) = parse_bearer_token(request.headers()) else {
        return unauthorized();
    };

    let Some(token_hash) = TokenHash::from_login_token_hex(&raw) else {
        return unauthorized();
    };

    let session = match state
        .user_session_query
        .as_ref()
        .get_by_token(&token_hash)
        .await
    {
        Ok(Some(s)) => s,
        Ok(None) => return unauthorized(),
        Err(e) => {
            return internal_error(e).into_response();
        }
    };

    request.extensions_mut().insert(AuthSession {
        user_id: session.user_id,
        token_hash,
    });

    next.run(request).await
}

pub async fn require_access_token(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let Some(secret) = parse_bearer_token(request.headers()) else {
        return unauthorized();
    };

    match authenticate_access_token(state.access_token_query.as_ref(), &secret).await {
        Ok(Some(token)) => request.extensions_mut().insert(token),
        Ok(None) => return unauthorized(),
        Err(e) => return internal_error(e).into_response(),
    };

    next.run(request).await
}
