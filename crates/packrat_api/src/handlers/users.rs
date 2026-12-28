use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use packrat_application::{CreateUserError, CreateUserUseCase};

use crate::dto::{CreateUserDto, SuccessBody, UserDto};
use crate::error::{ApiError, api_error, internal_error};
use crate::state::AppState;

pub async fn create_user_handler(
    State(state): State<AppState>,
    Json(body): Json<CreateUserDto>,
) -> Result<(StatusCode, Json<SuccessBody<UserDto>>), ApiError> {
    if !state.signup_enabled {
        return Err(api_error(StatusCode::FORBIDDEN, "signup is disabled"));
    }

    let use_case =
        CreateUserUseCase::new(state.user_command, state.user_query, state.password_hasher);

    match use_case.execute(&body.email, &body.password).await {
        Ok(user) => Ok((
            StatusCode::CREATED,
            Json(SuccessBody::new(UserDto::from_user(user))),
        )),
        Err(err) => Err(create_user_error(err)),
    }
}

fn create_user_error(err: CreateUserError) -> ApiError {
    let status = match err {
        CreateUserError::EmptyEmail
        | CreateUserError::InvalidEmail
        | CreateUserError::PasswordTooShort => StatusCode::BAD_REQUEST,
        CreateUserError::DuplicateEmail => StatusCode::CONFLICT,
        CreateUserError::Internal(_) => return internal_error(err),
    };
    api_error(status, err.to_string())
}
