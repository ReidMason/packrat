pub mod models;

pub use models::{DraftDetails, DraftEdits, DraftField, DraftId};

use crate::aggregates::asset::AssetTimestamp;
use crate::aggregates::photo::PhotoId;
use crate::aggregates::tenant::TenantId;
use crate::aggregates::user::UserId;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Draft {
    pub id: DraftId,
    pub tenant_id: TenantId,
    pub photo_id: PhotoId,
    pub added_by: UserId,
    pub created: AssetTimestamp,
    pub details: DraftDetails,
}
