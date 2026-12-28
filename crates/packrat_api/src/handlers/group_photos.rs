use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use packrat_application::{
    DraftCommandError, discard_group_photo, get_group_photo_picture, list_group_photos,
    retry_group_photo,
};
use packrat_domain::group_photo::GroupPhotoId;
use packrat_domain::tenant::TenantId;

use super::drafts::{command_error, ensure_can_edit, photo_response};
use crate::dto::{GroupPhotoDto, SuccessBody};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

fn not_found() -> ApiError {
    api_error(
        StatusCode::NOT_FOUND,
        "group photo not found; it may have been split or discarded",
    )
}

fn group_photo_error(err: DraftCommandError) -> ApiError {
    match err {
        DraftCommandError::NotFound => not_found(),
        err => command_error(err),
    }
}

pub async fn list_group_photos_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<SuccessBody<Vec<GroupPhotoDto>>>, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let found = list_group_photos(state.group_photo_query.as_ref(), TenantId::from(tenant_id))
        .await
        .map_err(internal_error)?;
    Ok(Json(SuccessBody::new(
        found.into_iter().map(GroupPhotoDto::from).collect(),
    )))
}

pub async fn get_group_photo_picture_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<impl IntoResponse, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let photo = get_group_photo_picture(
        state.group_photo_query.as_ref(),
        state.photo_query.as_ref(),
        TenantId::from(tenant_id),
        GroupPhotoId::from(id),
    )
    .await
    .map_err(internal_error)?
    .ok_or_else(not_found)?;
    Ok(photo_response(photo))
}

pub async fn retry_group_photo_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    retry_group_photo(
        state.group_photo_command.as_ref(),
        TenantId::from(tenant_id),
        GroupPhotoId::from(id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(group_photo_error)
}

pub async fn discard_group_photo_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    discard_group_photo(
        state.group_photo_command.as_ref(),
        TenantId::from(tenant_id),
        GroupPhotoId::from(id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(group_photo_error)
}
