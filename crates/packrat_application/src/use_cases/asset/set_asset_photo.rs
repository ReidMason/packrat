use packrat_domain::asset::AssetId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;

use crate::ports::{AssetCommandError, AssetCommandPort};

pub async fn execute(
    port: &dyn AssetCommandPort,
    tenant_id: TenantId,
    id: AssetId,
    photo: Option<Photo>,
) -> Result<(), AssetCommandError> {
    port.set_asset_photo(tenant_id, id, photo).await
}
