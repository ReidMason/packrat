use axum::Json;
use axum::extract::{Extension, Path, State};
use packrat_application::list_permissions;
use packrat_domain::tenant::TenantId;

use crate::dto::SuccessBody;
use crate::error::{ApiError, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

pub async fn list_permissions_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<SuccessBody<Vec<&'static str>>>, ApiError> {
    let held = list_permissions(
        state.authorization.as_ref(),
        session.user_id,
        TenantId::from(tenant_id),
    )
    .await
    .map_err(internal_error)?;
    Ok(Json(SuccessBody::new(
        held.into_iter().map(|slug| slug.as_str()).collect(),
    )))
}
