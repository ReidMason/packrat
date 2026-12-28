use packrat_domain::asset::{Asset, NewAsset};
use packrat_domain::tenant::TenantId;

use crate::ports::{AssetCommandError, AssetCommandPort};

pub async fn execute(
    port: &dyn AssetCommandPort,
    tenant_id: TenantId,
    new_asset: NewAsset,
) -> Result<Asset, AssetCommandError> {
    port.create_asset(tenant_id, new_asset).await
}
