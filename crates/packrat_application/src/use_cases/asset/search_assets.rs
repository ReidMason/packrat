use packrat_domain::tenant::TenantId;

use crate::asset_with_tags::AssetWithTags;
use crate::ports::{AssetQueryError, AssetQueryPort, AssetSearchQuery};

pub async fn execute(
    port: &dyn AssetQueryPort,
    tenant_id: TenantId,
    query: &AssetSearchQuery,
) -> Result<Vec<AssetWithTags>, AssetQueryError> {
    port.search_assets(tenant_id, query).await
}
