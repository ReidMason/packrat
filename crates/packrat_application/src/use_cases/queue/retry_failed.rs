use packrat_domain::tenant::TenantId;

use crate::ports::{DraftCommandError, QueuePort};

pub async fn execute(port: &dyn QueuePort, tenant_id: TenantId) -> Result<(), DraftCommandError> {
    port.retry_failed(tenant_id).await
}
