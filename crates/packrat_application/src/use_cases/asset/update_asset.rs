use packrat_domain::aggregates::partial_asset::PartialAsset;
use packrat_domain::asset::AssetId;
use packrat_domain::tenant::TenantId;

use crate::ports::{AssetCommandError, AssetCommandPort};

pub async fn execute(
    port: &dyn AssetCommandPort,
    tenant_id: TenantId,
    id: AssetId,
    changes: PartialAsset,
) -> Result<(), AssetCommandError> {
    port.update_asset(tenant_id, id, changes).await
}
