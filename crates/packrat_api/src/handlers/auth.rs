use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use packrat_application::{LoginError, LoginResponse, LoginUseCase, logout};

use crate::dto::{LoginDto, LoginRequestDto, SuccessBody};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

pub async fn login_handler(
    State(state): State<AppState>,
    Json(body): Json<LoginRequestDto>,
) -> Result<(StatusCode, Json<SuccessBody<LoginDto>>), ApiError> {
    let email = body.email.trim();
    let password = body.password.as_str();
    if email.is_empty() || password.is_empty() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "email and password must not be empty",
        ));
    }

    let use_case = LoginUseCase::new(
        state.user_query,
        state.user_session_command,
        state.password_hasher,
    );

    match use_case
        .execute(email.to_string(), password.to_string())
        .await
    {
        Ok(LoginResponse { user_id, token }) => Ok((
            StatusCode::OK,
            Json(SuccessBody::new(LoginDto { user_id, token })),
        )),
        Err(err @ LoginError::InvalidCredentials) => {
            Err(api_error(StatusCode::UNAUTHORIZED, err.to_string()))
        }
        Err(err @ LoginError::Internal(_)) => Err(internal_error(err)),
    }
}

pub async fn logout_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
) -> Result<StatusCode, ApiError> {
    logout(state.user_session_command.as_ref(), session.token_hash)
        .await
        .map_err(internal_error)?;
    Ok(StatusCode::NO_CONTENT)
}
