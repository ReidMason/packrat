use packrat_domain::asset::AssetId;
use packrat_domain::draft::DraftDetails;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::DraftWithAuthor;
use crate::ports::{DraftCommandError, DraftCommandPort};

pub async fn execute(
    port: &dyn DraftCommandPort,
    tenant_id: TenantId,
    added_by: UserId,
    photo: Photo,
    location: Option<AssetId>,
) -> Result<DraftWithAuthor, DraftCommandError> {
    port.add_draft(
        tenant_id,
        added_by,
        photo,
        DraftDetails::at_upload(location),
    )
    .await
}
