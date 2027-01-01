use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use packrat_application::{
    AccessTokenCommandError, create_access_token, list_access_tokens, revoke_access_token,
};
use packrat_domain::access_token::{AccessTokenId, AccessTokenName};

use crate::dto::{AccessTokenDto, CreateAccessTokenDto, CreatedAccessTokenDto, SuccessBody};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

pub async fn list_access_tokens_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
) -> Result<Json<SuccessBody<Vec<AccessTokenDto>>>, ApiError> {
    let tokens = list_access_tokens(state.access_token_query.as_ref(), session.user_id)
        .await
        .map_err(internal_error)?;
    let tokens = tokens.into_iter().map(AccessTokenDto::from_access_token);
    Ok(Json(SuccessBody::new(tokens.collect())))
}

pub async fn create_access_token_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Json(body): Json<CreateAccessTokenDto>,
) -> Result<(StatusCode, Json<SuccessBody<CreatedAccessTokenDto>>), ApiError> {
    let Some(name) = AccessTokenName::parse(&body.name) else {
        return Err(api_error(StatusCode::BAD_REQUEST, "name must not be empty"));
    };

    let (token, secret) = create_access_token(
        state.access_token_command.as_ref(),
        session.user_id,
        name,
        body.access.into(),
    )
    .await
    .map_err(internal_error)?;
    Ok((
        StatusCode::CREATED,
        Json(SuccessBody::new(CreatedAccessTokenDto::new(token, secret))),
    ))
}

pub async fn revoke_access_token_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    revoke_access_token(
        state.access_token_command.as_ref(),
        session.user_id,
        AccessTokenId::from(id),
    )
    .await
    .map(|()| StatusCode::NO_CONTENT)
    .map_err(|err| match err {
        AccessTokenCommandError::NotFound => api_error(StatusCode::NOT_FOUND, err.to_string()),
        AccessTokenCommandError::Persist(_) => internal_error(err),
    })
}
