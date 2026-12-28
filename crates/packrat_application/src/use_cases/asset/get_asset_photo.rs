use packrat_domain::asset::AssetId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;

use crate::ports::{AssetQueryError, AssetQueryPort, PhotoQueryError, PhotoQueryPort};

#[derive(Debug)]
pub enum GetAssetPhotoError {
    Asset(AssetQueryError),
    Photo(PhotoQueryError),
}

impl std::fmt::Display for GetAssetPhotoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Asset(err) => write!(f, "{err}"),
            Self::Photo(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for GetAssetPhotoError {}

pub async fn execute(
    assets: &dyn AssetQueryPort,
    photos: &dyn PhotoQueryPort,
    tenant_id: TenantId,
    id: AssetId,
) -> Result<Option<Photo>, GetAssetPhotoError> {
    let found = assets
        .get_asset_by_id(tenant_id, id)
        .await
        .map_err(GetAssetPhotoError::Asset)?;
    let Some(photo_id) = found.and_then(|found| found.asset.photo) else {
        return Ok(None);
    };
    photos
        .get_photo(tenant_id, photo_id)
        .await
        .map_err(GetAssetPhotoError::Photo)
}
