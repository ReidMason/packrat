use packrat_domain::asset::AssetId;
use packrat_domain::tenant::TenantId;

use crate::asset_with_tags::AssetWithTags;
use crate::ports::{AssetQueryError, AssetQueryPort};

pub async fn execute(
    port: &dyn AssetQueryPort,
    tenant_id: TenantId,
    id: AssetId,
) -> Result<Option<AssetWithTags>, AssetQueryError> {
    port.get_asset_by_id(tenant_id, id).await
}
