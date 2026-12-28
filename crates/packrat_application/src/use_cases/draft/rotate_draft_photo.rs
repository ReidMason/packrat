use packrat_domain::draft::DraftId;
use packrat_domain::tenant::TenantId;

use super::get_draft_photo;
use crate::ports::{
    DraftCommandPort, DraftQueryPort, InboxCommandError, PhotoEditError, PhotoEditorPort,
    PhotoQueryPort,
};
use crate::use_cases::GetInboxPhotoError;

#[derive(Debug)]
pub enum RotateDraftPhotoError {
    Read(GetInboxPhotoError),
    Edit(PhotoEditError),
    Store(InboxCommandError),
}

/// Turns the draft's photo a quarter clockwise.
pub async fn execute(
    drafts: &dyn DraftQueryPort,
    photos: &dyn PhotoQueryPort,
    editor: &dyn PhotoEditorPort,
    command: &dyn DraftCommandPort,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<(), RotateDraftPhotoError> {
    let photo = get_draft_photo(drafts, photos, tenant_id, id)
        .await
        .map_err(RotateDraftPhotoError::Read)?
        .ok_or(RotateDraftPhotoError::Store(InboxCommandError::NotFound))?;
    let rotated = editor
        .rotate(photo.clone())
        .await
        .map_err(RotateDraftPhotoError::Edit)?;
    command
        .replace_draft_photo(tenant_id, id, &photo, rotated)
        .await
        .map_err(RotateDraftPhotoError::Store)
}
