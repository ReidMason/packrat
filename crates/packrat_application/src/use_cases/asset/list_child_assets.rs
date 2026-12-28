use packrat_domain::asset::AssetId;
use packrat_domain::tenant::TenantId;

use crate::asset_with_tags::AssetWithTags;
use crate::ports::{AssetQueryError, AssetQueryPort};

pub async fn execute(
    port: &dyn AssetQueryPort,
    tenant_id: TenantId,
    parent_id: AssetId,
) -> Result<Vec<AssetWithTags>, AssetQueryError> {
    port.list_child_assets(tenant_id, parent_id).await
}
