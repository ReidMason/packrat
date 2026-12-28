use packrat_domain::draft::DraftId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;

use crate::ports::{DraftQueryPort, PhotoQueryPort};
use crate::use_cases::GetInboxPhotoError;

pub async fn execute(
    drafts: &dyn DraftQueryPort,
    photos: &dyn PhotoQueryPort,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<Option<Photo>, GetInboxPhotoError> {
    let found = drafts
        .get_draft(tenant_id, id)
        .await
        .map_err(GetInboxPhotoError::Inbox)?;
    let Some(found) = found else {
        return Ok(None);
    };
    photos
        .get_photo(tenant_id, found.draft.photo_id)
        .await
        .map_err(GetInboxPhotoError::Photo)
}
