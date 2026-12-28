use packrat_domain::asset::NewAsset;
use packrat_domain::tenant::TenantId;

use crate::asset_with_tags::AssetWithTags;
use crate::ports::{AssetCommandError, AssetCommandPort};

pub async fn execute(
    port: &dyn AssetCommandPort,
    tenant_id: TenantId,
    new_asset: NewAsset,
) -> Result<AssetWithTags, AssetCommandError> {
    port.create_asset(tenant_id, new_asset).await
}
