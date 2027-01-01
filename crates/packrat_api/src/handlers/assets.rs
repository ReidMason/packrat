use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use packrat_application::{
    AssetCommandError, AssetQueryError, AssetSearchQuery, create_asset, delete_asset, get_asset,
    get_asset_photo, list_assets, list_child_assets, search_assets, set_asset_photo, update_asset,
};
use packrat_domain::PermissionSlug;
use packrat_domain::aggregates::partial_asset::{ExpectedAsset, PartialAsset};
use packrat_domain::asset::{AssetDescription, AssetId, AssetName, NewAsset};
use packrat_domain::photo::Photo;
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;

use super::drafts::{parse_photo, photo_response};
use crate::authorization::ensure_tenant_permission;
use crate::dto::{AssetDto, CreateAssetDto, SearchAssetsDto, SuccessBody, UpdateAssetDto};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

pub(super) fn query_error(err: AssetQueryError) -> ApiError {
    match err {
        AssetQueryError::Infrastructure(_) => internal_error(err),
    }
}

fn command_error(err: AssetCommandError) -> ApiError {
    let status = match err {
        AssetCommandError::NotFound => StatusCode::NOT_FOUND,
        AssetCommandError::ParentNotFound | AssetCommandError::ParentInAnotherTenant => {
            StatusCode::BAD_REQUEST
        }
        AssetCommandError::ParentInsideAsset
        | AssetCommandError::ParentNotAContainer
        | AssetCommandError::ContainerNotEmpty
        | AssetCommandError::HasChildren
        | AssetCommandError::ChangedMeanwhile => StatusCode::CONFLICT,
        AssetCommandError::Persist(_) => return internal_error(err),
    };
    api_error(status, err.to_string())
}

pub(super) fn parse_description(text: Option<String>) -> Option<AssetDescription> {
    text.as_deref().and_then(AssetDescription::parse)
}

pub(super) fn parse_tags(names: &[String]) -> Result<Vec<TagName>, ApiError> {
    names
        .iter()
        .map(|name| TagName::parse(name))
        .collect::<Result<_, _>>()
        .map_err(|m| api_error(StatusCode::BAD_REQUEST, m))
}

fn non_blank(text: Option<String>) -> Option<String> {
    text.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub async fn list_child_assets_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<Json<SuccessBody<Vec<AssetDto>>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsRead).await?;
    let entities = list_child_assets(
        state.query.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
    )
    .await
    .map_err(query_error)?;
    Ok(Json(SuccessBody::new(
        entities
            .into_iter()
            .map(AssetDto::from_asset_with_tags)
            .collect(),
    )))
}

pub async fn search_assets_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
    Json(body): Json<SearchAssetsDto>,
) -> Result<Json<SuccessBody<Vec<AssetDto>>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsRead).await?;
    let query = AssetSearchQuery {
        name: non_blank(body.name),
        fuzzyname: non_blank(body.fuzzyname),
        text: non_blank(body.text),
    };
    if query == AssetSearchQuery::default() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "at least one of name, fuzzyname or text must be a non-empty string",
        ));
    }
    let entities = search_assets(state.query.as_ref(), TenantId::from(tenant_id), &query)
        .await
        .map_err(query_error)?;
    Ok(Json(SuccessBody::new(
        entities
            .into_iter()
            .map(AssetDto::from_asset_with_tags)
            .collect(),
    )))
}

pub async fn list_assets_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<SuccessBody<Vec<AssetDto>>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsRead).await?;
    let entities = list_assets(state.query.as_ref(), TenantId::from(tenant_id))
        .await
        .map_err(query_error)?;
    let dtos: Vec<AssetDto> = entities
        .into_iter()
        .map(AssetDto::from_asset_with_tags)
        .collect();
    Ok(Json(SuccessBody::new(dtos)))
}

pub async fn create_asset_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
    Json(body): Json<CreateAssetDto>,
) -> Result<(StatusCode, Json<SuccessBody<AssetDto>>), ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    if body.name.trim().is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "name must not be empty"));
    }
    let tags = parse_tags(&body.tags)?;
    let entity = create_asset(
        state.command.as_ref(),
        TenantId::from(tenant_id),
        NewAsset {
            name: AssetName::from(body.name),
            description: parse_description(body.description),
            parent: body.parent_id.map(AssetId::from),
            is_container: body.is_container,
            tags,
        },
    )
    .await
    .map_err(command_error)?;
    Ok((
        StatusCode::CREATED,
        Json(SuccessBody::new(AssetDto::from_asset_with_tags(entity))),
    ))
}

pub async fn get_asset_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<Json<SuccessBody<AssetDto>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsRead).await?;
    match get_asset(
        state.query.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
    )
    .await
    .map_err(query_error)?
    {
        Some(e) => Ok(Json(SuccessBody::new(AssetDto::from_asset_with_tags(e)))),
        None => Err(api_error(StatusCode::NOT_FOUND, "asset not found")),
    }
}

pub async fn get_asset_photo_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<impl IntoResponse, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsRead).await?;
    let photo = get_asset_photo(
        state.query.as_ref(),
        state.photo_query.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
    )
    .await
    .map_err(internal_error)?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "photo not found"))?;
    Ok(photo_response(photo))
}

async fn change_photo(
    state: &AppState,
    tenant_id: i64,
    id: i64,
    photo: Option<Photo>,
) -> Result<StatusCode, ApiError> {
    set_asset_photo(
        state.command.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
        photo,
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(command_error)
}

pub async fn set_asset_photo_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    body: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    change_photo(&state, tenant_id, id, Some(parse_photo(body)?)).await
}

pub async fn remove_asset_photo_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    change_photo(&state, tenant_id, id, None).await
}

pub async fn update_asset_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    Json(body): Json<UpdateAssetDto>,
) -> Result<StatusCode, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    if body.name.as_ref().is_some_and(|n| n.trim().is_empty()) {
        return Err(api_error(StatusCode::BAD_REQUEST, "name must not be empty"));
    }
    let changes = PartialAsset {
        name: body.name.map(AssetName::from),
        description: body.description.map(parse_description),
        parent: body.parent_id.map(|parent| parent.map(AssetId::from)),
        is_container: body.is_container,
        add_tags: parse_tags(&body.add_tags)?,
        remove_tags: Vec::new(),
        expected: ExpectedAsset {
            description: body.expected.description.map(parse_description),
            parent: body
                .expected
                .parent_id
                .map(|parent| parent.map(AssetId::from)),
        },
    };
    update_asset(
        state.command.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
        changes,
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(command_error)
}

pub async fn delete_asset_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsDelete).await?;
    delete_asset(
        state.command.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(command_error)
}
