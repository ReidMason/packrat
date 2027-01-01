use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use packrat_application::create_access_token;
use packrat_domain::access_token::AccessTokenName;

use crate::dto::{CreateAccessTokenDto, CreatedAccessTokenDto, SuccessBody};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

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
