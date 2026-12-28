use packrat_domain::draft::{DraftEdits, DraftId, DraftRevision};
use packrat_domain::tenant::TenantId;

use crate::ports::{DraftCommandError, DraftCommandPort};

pub async fn execute(
    port: &dyn DraftCommandPort,
    tenant_id: TenantId,
    id: DraftId,
    edits: DraftEdits,
) -> Result<DraftRevision, DraftCommandError> {
    port.edit_draft(tenant_id, id, edits).await
}
