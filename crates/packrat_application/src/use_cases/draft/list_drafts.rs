use packrat_domain::tenant::TenantId;

use crate::DraftWithAuthor;
use crate::ports::{DraftQueryPort, InboxQueryError};

pub async fn execute(
    port: &dyn DraftQueryPort,
    tenant_id: TenantId,
) -> Result<Vec<DraftWithAuthor>, InboxQueryError> {
    port.list_drafts(tenant_id).await
}
