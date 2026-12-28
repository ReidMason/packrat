use packrat_domain::draft::DraftId;
use packrat_domain::tenant::TenantId;

use crate::ports::{DraftCommandPort, InboxCommandError};

pub async fn execute(
    port: &dyn DraftCommandPort,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<(), InboxCommandError> {
    port.discard_draft(tenant_id, id).await
}
