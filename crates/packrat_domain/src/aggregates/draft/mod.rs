pub mod models;

pub use models::{DraftDetails, DraftEdits, DraftField, DraftId, DraftRevision, DraftState};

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
    pub state: DraftState,
    /// How often getting suggested details was attempted since the draft was added or last retried
    /// by hand, including any attempt under way.
    pub attempts: u32,
    /// Whether the last attempt failed because the model server turned Packrat away, which only the
    /// host can fix.
    pub model_refused: bool,
    pub revision: DraftRevision,
    pub details: DraftDetails,
}

impl Draft {
    /// Whether the last attempt failed and another will follow by itself.
    pub fn is_retrying(&self) -> bool {
        self.state == DraftState::Waiting && self.attempts > 0
    }
}
