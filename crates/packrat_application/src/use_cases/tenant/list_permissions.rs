use packrat_domain::PermissionSlug;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::ports::AuthorizationQueryPort;

/// What the person may do in the workspace. Empty if they are not a member.
pub async fn execute(
    port: &dyn AuthorizationQueryPort,
    user_id: UserId,
    tenant_id: TenantId,
) -> Result<Vec<PermissionSlug>, String> {
    let mut held = Vec::new();
    for slug in PermissionSlug::ALL {
        if port.user_has_permission(user_id, tenant_id, slug).await? {
            held.push(slug);
        }
    }
    Ok(held)
}
