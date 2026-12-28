use packrat_domain::asset::{Asset, AssetId, AssetName};
use packrat_domain::tenant::TenantId;

use crate::ports::{AssetCommandError, AssetCommandPort};

pub async fn execute(
    port: &dyn AssetCommandPort,
    tenant_id: TenantId,
    name: AssetName,
    parent: Option<AssetId>,
) -> Result<Asset, AssetCommandError> {
    port.create_asset(tenant_id, name, parent).await
}
