use packrat_domain::tenant::TenantId;

use crate::asset_with_tags::AssetWithTags;
use crate::ports::{AssetQueryError, AssetQueryPort};

pub async fn execute(
    port: &dyn AssetQueryPort,
    tenant_id: TenantId,
) -> Result<Vec<AssetWithTags>, AssetQueryError> {
    port.list_active_assets(tenant_id).await
}
