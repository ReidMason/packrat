use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use packrat_application::{
    DetailSuggestionError, DetailSuggestionPort, SuggestDetailsError, SuggestForAssetError,
    SuggestionSource, TypedDetails, TypedDetailsError, suggest_details, suggest_for_asset,
};
use packrat_domain::PermissionSlug;
use packrat_domain::asset::AssetId;
use packrat_domain::tenant::TenantId;

use crate::authorization::ensure_tenant_permission;
use crate::dto::{AssetImprovementsDto, SuccessBody, SuggestDetailsDto, SuggestedDetailsDto};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

fn suggestion_error(err: SuggestDetailsError) -> ApiError {
    let SuggestDetailsError::Model(err) = err else {
        return internal_error(err);
    };
    tracing::warn!(error = %err, "suggesting details failed");
    let (status, message) = match err {
        DetailSuggestionError::TimedOut => (
            StatusCode::GATEWAY_TIMEOUT,
            "the model took too long to reply; try again or carry on without it",
        ),
        DetailSuggestionError::Unreachable(_) | DetailSuggestionError::Unavailable(_) => (
            StatusCode::BAD_GATEWAY,
            "the model could not be used; try again or carry on without it",
        ),
        DetailSuggestionError::Refused(_) => (
            StatusCode::BAD_GATEWAY,
            "the model isn't working; ask whoever hosts Packrat to check its model settings, or carry on without it",
        ),
        DetailSuggestionError::InvalidReply(_) => (
            StatusCode::BAD_GATEWAY,
            "the model's reply could not be used; try again or carry on without it",
        ),
    };
    api_error(status, message)
}

fn text_error(err: TypedDetailsError) -> ApiError {
    api_error(StatusCode::BAD_REQUEST, err.to_string())
}

fn configured_model(state: &AppState) -> Result<&dyn DetailSuggestionPort, ApiError> {
    state.model.as_deref().ok_or_else(|| {
        api_error(
            StatusCode::NOT_FOUND,
            "this server has no model set up for suggestions",
        )
    })
}

pub async fn suggest_details_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
    Json(body): Json<SuggestDetailsDto>,
) -> Result<Json<SuccessBody<SuggestedDetailsDto>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    let model = configured_model(&state)?;
    let typed = TypedDetails::parse(&body.name, &body.description).map_err(text_error)?;
    let details = suggest_details(
        model,
        state.tag_query.as_ref(),
        state.draft_query.as_ref(),
        TenantId::from(tenant_id),
        &SuggestionSource::Text(typed),
        None,
    )
    .await
    .map_err(suggestion_error)?;
    Ok(Json(SuccessBody::new(details.into())))
}

pub async fn suggest_for_asset_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<Json<SuccessBody<AssetImprovementsDto>>, ApiError> {
    ensure_tenant_permission(&state, &session, tenant_id, PermissionSlug::AssetsWrite).await?;
    let improvements = suggest_for_asset(
        configured_model(&state)?,
        state.query.as_ref(),
        state.photo_query.as_ref(),
        state.tag_query.as_ref(),
        state.draft_query.as_ref(),
        TenantId::from(tenant_id),
        AssetId::from(id),
    )
    .await
    .map_err(|err| match err {
        SuggestForAssetError::NotFound => api_error(StatusCode::NOT_FOUND, err.to_string()),
        SuggestForAssetError::Text(err) => text_error(err),
        SuggestForAssetError::Details(err) => suggestion_error(err),
        SuggestForAssetError::Asset(_) | SuggestForAssetError::Photo(_) => internal_error(err),
    })?;
    Ok(Json(SuccessBody::new(improvements.into())))
}
