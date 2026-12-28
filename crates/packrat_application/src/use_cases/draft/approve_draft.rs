use packrat_domain::draft::DraftId;
use packrat_domain::tenant::TenantId;

use crate::AssetWithTags;
use crate::ports::{DraftApproval, DraftCommandPort, InboxCommandError};

pub async fn execute(
    port: &dyn DraftCommandPort,
    tenant_id: TenantId,
    id: DraftId,
    approval: DraftApproval,
) -> Result<AssetWithTags, InboxCommandError> {
    port.approve_draft(tenant_id, id, approval).await
}
