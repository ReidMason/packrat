use packrat_domain::tenant::TenantId;

use crate::DraftWithAuthor;
use crate::ports::{DraftQueryError, DraftQueryPort};

pub async fn execute(
    port: &dyn DraftQueryPort,
    tenant_id: TenantId,
) -> Result<Vec<DraftWithAuthor>, DraftQueryError> {
    port.list_drafts(tenant_id).await
}
