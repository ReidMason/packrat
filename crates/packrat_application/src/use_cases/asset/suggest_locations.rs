use packrat_domain::tenant::TenantId;

use crate::location_ranking::{AssetProfile, LocationSuggestion, rank_locations};
use crate::ports::{AssetQueryError, AssetQueryPort};

pub async fn execute(
    port: &dyn AssetQueryPort,
    tenant_id: TenantId,
    profile: &AssetProfile,
) -> Result<Vec<LocationSuggestion>, AssetQueryError> {
    let assets = port.list_active_assets(tenant_id).await?;
    Ok(rank_locations(profile, &assets))
}
