use packrat_domain::draft::DraftId;
use packrat_domain::tenant::TenantId;

use crate::DraftWithAuthor;
use crate::ports::{DraftQueryPort, InboxQueryError};

pub async fn execute(
    port: &dyn DraftQueryPort,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<Option<DraftWithAuthor>, InboxQueryError> {
    port.get_draft(tenant_id, id).await
}
