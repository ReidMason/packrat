use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use packrat_application::{
    DraftApproval, InboxCommandError, RotateDraftPhotoError, add_draft, add_group_photo,
    approve_draft, discard_draft, edit_draft, get_draft, get_draft_photo, list_drafts,
    locate_drafts, retry_draft, retry_failed, rotate_draft_photo,
};
use packrat_domain::PermissionSlug;
use packrat_domain::asset::{AssetId, AssetName};
use packrat_domain::draft::{DraftEdits, DraftId, DraftRevision};
use packrat_domain::photo::{Photo, PhotoError};
use packrat_domain::tenant::TenantId;

use super::assets::{parse_description, parse_tags};
use crate::authorization::ensure_tenant_permission;
use crate::dto::{
    AddDraftQuery, AddedPhotoDto, ApproveDraftDto, AssetDto, DraftDto, EditDraftDto,
    EditedDraftDto, LocatedDraftDto, SuccessBody,
};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

fn photo_error(err: PhotoError) -> ApiError {
    let status = match err {
        PhotoError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        PhotoError::UnsupportedFormat => StatusCode::UNSUPPORTED_MEDIA_TYPE,
    };
    api_error(status, err.to_string())
}

fn body_error(err: BytesRejection) -> ApiError {
    match err.status() {
        StatusCode::PAYLOAD_TOO_LARGE => photo_error(PhotoError::TooLarge),
        status => api_error(status, "could not read the photo"),
    }
}

pub(super) fn parse_photo(body: Result<Bytes, BytesRejection>) -> Result<Photo, ApiError> {
    Photo::parse(body.map_err(body_error)?.into()).map_err(photo_error)
}

pub(super) fn command_error(err: InboxCommandError) -> ApiError {
    let status = match err {
        InboxCommandError::NotFound => StatusCode::NOT_FOUND,
        InboxCommandError::LocationNotFound => StatusCode::BAD_REQUEST,
        InboxCommandError::NameMissing
        | InboxCommandError::ChangedMeanwhile
        | InboxCommandError::LocationNotAContainer => StatusCode::CONFLICT,
        InboxCommandError::Persist(_) => return internal_error(err),
    };
    api_error(status, err.to_string())
}

fn draft_not_found() -> ApiError {
    command_error(InboxCommandError::NotFound)
}

pub(super) async fn ensure_can_edit(
    state: &AppState,
    session: &AuthSession,
    tenant_id: i64,
) -> Result<(), ApiError> {
    ensure_tenant_permission(state, session, tenant_id, PermissionSlug::AssetsWrite).await
}

pub async fn list_drafts_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<SuccessBody<Vec<DraftDto>>>, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let drafts = list_drafts(state.draft_query.as_ref(), TenantId::from(tenant_id))
        .await
        .map_err(internal_error)?;
    Ok(Json(SuccessBody::new(
        drafts.into_iter().map(DraftDto::from).collect(),
    )))
}

pub async fn locate_drafts_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<SuccessBody<Vec<LocatedDraftDto>>>, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let located = locate_drafts(
        state.draft_query.as_ref(),
        state.query.as_ref(),
        TenantId::from(tenant_id),
    )
    .await
    .map_err(internal_error)?;
    Ok(Json(SuccessBody::new(
        located.into_iter().map(LocatedDraftDto::from).collect(),
    )))
}

pub async fn add_draft_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
    Query(query): Query<AddDraftQuery>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let photo = parse_photo(body)?;
    let tenant_id = TenantId::from(tenant_id);
    let location = query.location_id.map(AssetId::from);
    let has_model = state.model.is_some();
    if query.several_things {
        let added = add_group_photo(
            state.group_photo_command.as_ref(),
            state.draft_command.as_ref(),
            tenant_id,
            session.user_id,
            photo,
            location,
            has_model,
        )
        .await
        .map_err(command_error)?;
        let added = Json(SuccessBody::new(AddedPhotoDto::from(added)));
        return Ok((StatusCode::CREATED, added).into_response());
    }
    let draft = add_draft(
        state.draft_command.as_ref(),
        tenant_id,
        session.user_id,
        photo,
        location,
        has_model,
    )
    .await
    .map_err(command_error)?;
    let draft = Json(SuccessBody::new(DraftDto::from(draft)));
    Ok((StatusCode::CREATED, draft).into_response())
}

pub async fn get_draft_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<Json<SuccessBody<DraftDto>>, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let draft = get_draft(
        state.draft_query.as_ref(),
        TenantId::from(tenant_id),
        DraftId::from(id),
    )
    .await
    .map_err(internal_error)?
    .ok_or_else(draft_not_found)?;
    Ok(Json(SuccessBody::new(DraftDto::from(draft))))
}

pub async fn get_draft_photo_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<impl IntoResponse, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let photo = get_draft_photo(
        state.draft_query.as_ref(),
        state.photo_query.as_ref(),
        TenantId::from(tenant_id),
        DraftId::from(id),
    )
    .await
    .map_err(internal_error)?
    .ok_or_else(draft_not_found)?;
    Ok(photo_response(photo))
}

pub async fn rotate_draft_photo_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    rotate_draft_photo(
        state.draft_query.as_ref(),
        state.photo_query.as_ref(),
        state.photo_editor.as_ref(),
        state.draft_command.as_ref(),
        TenantId::from(tenant_id),
        DraftId::from(id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(|err| match err {
        RotateDraftPhotoError::Read(err) => internal_error(err),
        RotateDraftPhotoError::Edit(_) => api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "this photo can't be rotated",
        ),
        RotateDraftPhotoError::Store(InboxCommandError::ChangedMeanwhile) => api_error(
            StatusCode::CONFLICT,
            "someone else just rotated this photo; check it and try again",
        ),
        RotateDraftPhotoError::Store(err) => command_error(err),
    })
}

pub async fn edit_draft_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    Json(body): Json<EditDraftDto>,
) -> Result<Json<SuccessBody<EditedDraftDto>>, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let edits = DraftEdits {
        name: body
            .name
            .map(|name| name.as_deref().and_then(AssetName::parse)),
        description: body.description.map(parse_description),
        tags: body.tags.as_deref().map(parse_tags).transpose()?,
        location: body.location_id.map(|id| id.map(AssetId::from)),
        is_container: body.is_container,
    };
    edit_draft(
        state.draft_command.as_ref(),
        TenantId::from(tenant_id),
        DraftId::from(id),
        edits,
    )
    .await
    .map(|revision| {
        Json(SuccessBody::new(EditedDraftDto {
            revision: revision.into(),
        }))
    })
    .map_err(command_error)
}

pub async fn approve_draft_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    body: Option<Json<ApproveDraftDto>>,
) -> Result<(StatusCode, Json<SuccessBody<AssetDto>>), ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let Json(body) = body.unwrap_or_default();
    let asset = approve_draft(
        state.draft_command.as_ref(),
        TenantId::from(tenant_id),
        DraftId::from(id),
        DraftApproval {
            location: body.location_id.map(|id| id.map(AssetId::from)),
            revision: body.revision.map(DraftRevision::from),
        },
    )
    .await
    .map_err(command_error)?;
    Ok((
        StatusCode::CREATED,
        Json(SuccessBody::new(AssetDto::from_asset_with_tags(asset))),
    ))
}

pub async fn retry_draft_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    retry_draft(
        state.draft_command.as_ref(),
        TenantId::from(tenant_id),
        DraftId::from(id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(command_error)
}

pub async fn retry_failed_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    retry_failed(state.queue.as_ref(), TenantId::from(tenant_id))
        .await
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(command_error)
}

pub async fn discard_draft_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    discard_draft(
        state.draft_command.as_ref(),
        TenantId::from(tenant_id),
        DraftId::from(id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(command_error)
}

pub(super) fn photo_response(photo: Photo) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, photo.format().media_type()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        photo.into_bytes(),
    )
}
