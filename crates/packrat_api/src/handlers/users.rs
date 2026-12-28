use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use packrat_application::{CreateUserError, CreateUserUseCase};

use crate::dto::{CreateUserDto, ErrorBody, SuccessBody, UserDto};
use crate::state::AppState;

pub async fn create_user_handler(
    State(state): State<AppState>,
    Json(body): Json<CreateUserDto>,
) -> Result<(StatusCode, Json<SuccessBody<UserDto>>), (StatusCode, Json<ErrorBody>)> {
    let use_case = CreateUserUseCase::new(state.user_command, state.user_query);

    match use_case.execute(&body.email, &body.password).await {
        Ok(user) => Ok((
            StatusCode::CREATED,
            Json(SuccessBody::new(UserDto::from_user(user))),
        )),
        Err(err) => {
            let status = match &err {
                CreateUserError::EmptyEmail | CreateUserError::InvalidEmail => {
                    StatusCode::BAD_REQUEST
                }
                CreateUserError::DuplicateEmail => StatusCode::CONFLICT,
                CreateUserError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            Err((status, Json(ErrorBody::message(err.to_string()))))
        }
    }
}
