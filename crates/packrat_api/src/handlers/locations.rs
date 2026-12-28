use axum::Json;
use axum::extract::{Extension, Path, State};
use packrat_application::{AssetProfile, suggest_locations};
use packrat_domain::PermissionSlug;
use packrat_domain::asset::AssetId;
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;

use super::assets::{parse_description, query_error};
use crate::authorization::ensure_tenant_permission;
use crate::dto::{LocationSuggestionDto, SuccessBody, SuggestLocationsDto};
use crate::error::ApiError;
use crate::middleware::AuthSession;
use crate::state::AppState;

pub async fn suggest_locations_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
    Json(body): Json<SuggestLocationsDto>,
) -> Result<Json<SuccessBody<Vec<LocationSuggestionDto>>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsRead).await?;
    let profile = AssetProfile {
        id: body.asset_id.map(AssetId::from),
        name: body.name,
        description: parse_description(body.description),
        tags: body
            .tags
            .iter()
            .filter_map(|name| TagName::parse(name).ok())
            .collect(),
    };
    let suggestions = suggest_locations(state.query.as_ref(), TenantId::from(tenant_id), &profile)
        .await
        .map_err(query_error)?;
    Ok(Json(SuccessBody::new(
        suggestions.into_iter().map(Into::into).collect(),
    )))
}
