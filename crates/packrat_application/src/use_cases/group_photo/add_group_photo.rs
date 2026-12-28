use packrat_domain::asset::AssetId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::ports::{DraftCommandError, DraftCommandPort, GroupPhotoCommandPort};
use crate::use_cases::draft::add_draft;
use crate::{DraftWithAuthor, GroupPhotoWithAuthor};

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum AddedPhoto {
    GroupPhoto(GroupPhotoWithAuthor),
    Draft(DraftWithAuthor),
}

/// Without a model nothing will split the photo, so it becomes an ordinary draft.
pub async fn execute(
    group_photos: &dyn GroupPhotoCommandPort,
    drafts: &dyn DraftCommandPort,
    tenant_id: TenantId,
    added_by: UserId,
    photo: Photo,
    location: Option<AssetId>,
    has_model: bool,
) -> Result<AddedPhoto, DraftCommandError> {
    if has_model {
        group_photos
            .add_group_photo(tenant_id, added_by, photo, location)
            .await
            .map(AddedPhoto::GroupPhoto)
    } else {
        add_draft::execute(drafts, tenant_id, added_by, photo, location, has_model)
            .await
            .map(AddedPhoto::Draft)
    }
}
