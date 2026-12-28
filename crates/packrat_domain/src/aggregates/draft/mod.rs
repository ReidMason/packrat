pub mod models;

pub use models::{DraftDetails, DraftEdits, DraftField, DraftId, DraftRevision, DraftState};

use crate::aggregates::asset::AssetTimestamp;
use crate::aggregates::photo::PhotoId;
use crate::aggregates::tenant::TenantId;
use crate::aggregates::user::UserId;

/// Keeps every draft waiting, whatever its photo.
#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum ModelProblem {
    Unreachable,
    /// The model server turned Packrat away, which only the host can fix.
    Refused,
}

impl ModelProblem {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::Refused => "refused",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Unreachable, Self::Refused]
            .into_iter()
            .find(|problem| problem.as_str() == value)
    }
}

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
    /// Why the model could not be used at all when it was last asked about this draft.
    pub model_problem: Option<ModelProblem>,
    pub revision: DraftRevision,
    pub details: DraftDetails,
}

impl Draft {
    /// Whether the last attempt failed and another will follow by itself.
    pub fn is_retrying(&self) -> bool {
        self.state == DraftState::Waiting && self.attempts > 0
    }
}
