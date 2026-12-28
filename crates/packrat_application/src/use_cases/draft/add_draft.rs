use packrat_domain::asset::AssetId;
use packrat_domain::draft::{DraftDetails, DraftState};
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::DraftWithAuthor;
use crate::ports::{DraftCommandPort, InboxCommandError};

/// Without a model nothing will fill the draft in, so it is ready at once.
pub async fn execute(
    port: &dyn DraftCommandPort,
    tenant_id: TenantId,
    added_by: UserId,
    photo: Photo,
    location: Option<AssetId>,
    has_model: bool,
) -> Result<DraftWithAuthor, InboxCommandError> {
    let state = if has_model {
        DraftState::Waiting
    } else {
        DraftState::Ready
    };
    port.add_draft(
        tenant_id,
        added_by,
        photo,
        DraftDetails::at_upload(location),
        state,
    )
    .await
}
