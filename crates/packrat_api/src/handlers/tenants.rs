use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use packrat_application::{TenantCommandError, create_tenant, list_tenants_for_user};
use packrat_domain::tenant::TenantName;

use crate::dto::{CreateTenantDto, SuccessBody, TenantDto};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

pub async fn create_tenant_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Json(body): Json<CreateTenantDto>,
) -> Result<(StatusCode, Json<SuccessBody<TenantDto>>), ApiError> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "name must not be empty"));
    }

    match create_tenant(
        state.tenant_command.as_ref(),
        session.user_id,
        TenantName::from(name),
    )
    .await
    {
        Ok(tenant) => Ok((
            StatusCode::CREATED,
            Json(SuccessBody::new(TenantDto::from_tenant(tenant))),
        )),
        Err(err @ TenantCommandError::Persist(_)) => Err(internal_error(err)),
    }
}

pub async fn list_my_tenants_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
) -> Result<Json<SuccessBody<Vec<TenantDto>>>, ApiError> {
    let tenants = list_tenants_for_user(state.tenant_query.as_ref(), session.user_id)
        .await
        .map_err(internal_error)?;
    Ok(Json(SuccessBody::new(
        tenants.into_iter().map(TenantDto::from_tenant).collect(),
    )))
}
