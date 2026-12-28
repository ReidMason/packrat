use packrat_domain::group_photo::GroupPhotoId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;

use crate::ports::{GroupPhotoQueryPort, PhotoQueryPort};
use crate::use_cases::draft::GetDraftPhotoError;

pub async fn execute(
    group_photos: &dyn GroupPhotoQueryPort,
    photos: &dyn PhotoQueryPort,
    tenant_id: TenantId,
    id: GroupPhotoId,
) -> Result<Option<Photo>, GetDraftPhotoError> {
    let found = group_photos
        .get_group_photo(tenant_id, id)
        .await
        .map_err(GetDraftPhotoError::Draft)?;
    let Some(found) = found else {
        return Ok(None);
    };
    photos
        .get_photo(tenant_id, found.group_photo.photo_id)
        .await
        .map_err(GetDraftPhotoError::Photo)
}
