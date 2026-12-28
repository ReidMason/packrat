use packrat_domain::draft::DraftId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;

use crate::ports::{DraftQueryError, DraftQueryPort, PhotoQueryError, PhotoQueryPort};

#[derive(Debug)]
pub enum GetDraftPhotoError {
    Draft(DraftQueryError),
    Photo(PhotoQueryError),
}

impl std::fmt::Display for GetDraftPhotoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Draft(err) => write!(f, "{err}"),
            Self::Photo(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for GetDraftPhotoError {}

pub async fn execute(
    drafts: &dyn DraftQueryPort,
    photos: &dyn PhotoQueryPort,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<Option<Photo>, GetDraftPhotoError> {
    let found = drafts
        .get_draft(tenant_id, id)
        .await
        .map_err(GetDraftPhotoError::Draft)?;
    let Some(found) = found else {
        return Ok(None);
    };
    photos
        .get_photo(tenant_id, found.draft.photo_id)
        .await
        .map_err(GetDraftPhotoError::Photo)
}
