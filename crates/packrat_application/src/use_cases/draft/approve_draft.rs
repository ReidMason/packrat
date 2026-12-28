use packrat_domain::asset::AssetId;
use packrat_domain::draft::DraftId;
use packrat_domain::tenant::TenantId;

use crate::AssetWithTags;
use crate::ports::{DraftCommandError, DraftCommandPort};

pub async fn execute(
    port: &dyn DraftCommandPort,
    tenant_id: TenantId,
    id: DraftId,
    location: Option<Option<AssetId>>,
) -> Result<AssetWithTags, DraftCommandError> {
    port.approve_draft(tenant_id, id, location).await
}
