use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use packrat_application::{TagCommandError, TagQueryError, ensure_tag, list_tags, set_asset_tags};
use packrat_domain::PermissionSlug;
use packrat_domain::asset::AssetId;
use packrat_domain::tag::{TagId, TagName};
use packrat_domain::tenant::TenantId;

use crate::authorization::ensure_tenant_permission;
use crate::dto::{CreateTagDto, SearchTagsDto, SetAssetTagsDto, SuccessBody, TagDto};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

fn query_error(err: TagQueryError) -> ApiError {
    match err {
        TagQueryError::Infrastructure(_) => internal_error(err),
    }
}

fn command_error(err: TagCommandError) -> ApiError {
    let status = match err {
        TagCommandError::AssetNotFound | TagCommandError::TagNotFound => StatusCode::NOT_FOUND,
        TagCommandError::AssetInAnotherTenant => StatusCode::BAD_REQUEST,
        TagCommandError::Persist(_) => return internal_error(err),
    };
    api_error(status, err.to_string())
}

pub async fn search_tags_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
    Json(body): Json<SearchTagsDto>,
) -> Result<Json<SuccessBody<Vec<TagDto>>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsRead).await?;
    let prefix = body.prefix.as_deref().and_then(|s| {
        let t = s.trim();
        if t.is_empty() { None } else { Some(t) }
    });
    let tags = list_tags(state.tag_query.as_ref(), TenantId::from(tenant_id), prefix)
        .await
        .map_err(query_error)?;
    Ok(Json(SuccessBody::new(
        tags.into_iter().map(TagDto::from_tag).collect(),
    )))
}

pub async fn ensure_tag_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
    Json(body): Json<CreateTagDto>,
) -> Result<Json<SuccessBody<TagDto>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    let name = TagName::parse(&body.name).map_err(|m| api_error(StatusCode::BAD_REQUEST, m))?;
    let tag = ensure_tag(state.tag_command.as_ref(), TenantId::from(tenant_id), name)
        .await
        .map_err(command_error)?;
    Ok(Json(SuccessBody::new(TagDto::from_tag(tag))))
}

pub async fn set_asset_tags_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    Json(body): Json<SetAssetTagsDto>,
) -> Result<StatusCode, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    let tag_ids: Vec<TagId> = body.tag_ids.into_iter().map(TagId::from).collect();
    set_asset_tags(
        state.tag_command.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
        tag_ids,
    )
    .await
    .map_err(command_error)?;
    Ok(StatusCode::NO_CONTENT)
}
