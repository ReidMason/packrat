use packrat_domain::asset::AssetId;
use packrat_domain::tenant::TenantId;

use crate::ports::{AssetCommandError, AssetCommandPort};

pub async fn execute(
    port: &dyn AssetCommandPort,
    tenant_id: TenantId,
    id: AssetId,
) -> Result<(), AssetCommandError> {
    port.delete_asset(tenant_id, id).await
}
