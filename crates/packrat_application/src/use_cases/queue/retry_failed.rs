use packrat_domain::tenant::TenantId;

use crate::ports::{InboxCommandError, QueuePort};

pub async fn execute(port: &dyn QueuePort, tenant_id: TenantId) -> Result<(), InboxCommandError> {
    port.retry_failed(tenant_id).await
}
