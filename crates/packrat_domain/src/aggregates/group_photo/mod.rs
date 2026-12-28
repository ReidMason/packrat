pub mod models;

pub use models::{GroupPhotoId, GroupPhotoState};

use crate::aggregates::asset::{AssetId, AssetTimestamp};
use crate::aggregates::draft::ModelProblem;
use crate::aggregates::photo::PhotoId;
use crate::aggregates::tenant::TenantId;
use crate::aggregates::user::UserId;

/// A photo of several things, waiting to be split into drafts.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct GroupPhoto {
    pub id: GroupPhotoId,
    pub tenant_id: TenantId,
    pub photo_id: PhotoId,
    pub added_by: UserId,
    /// The location a person chose for everything in the photo.
    pub location: Option<AssetId>,
    pub created: AssetTimestamp,
    pub state: GroupPhotoState,
    /// How often splitting was attempted, including any attempt under way.
    pub attempts: u32,
    /// Why the model could not be used at all when it was last asked about this photo.
    pub model_problem: Option<ModelProblem>,
}

impl GroupPhoto {
    /// Whether the last attempt failed and another will follow by itself.
    pub fn is_retrying(&self) -> bool {
        self.state == GroupPhotoState::Waiting && self.attempts > 0
    }
}
