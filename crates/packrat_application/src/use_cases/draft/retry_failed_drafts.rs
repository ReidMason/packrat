use packrat_domain::tenant::TenantId;

use crate::ports::{DraftCommandError, DraftCommandPort};

pub async fn execute(
    port: &dyn DraftCommandPort,
    tenant_id: TenantId,
) -> Result<(), DraftCommandError> {
    port.retry_failed_drafts(tenant_id).await
}
