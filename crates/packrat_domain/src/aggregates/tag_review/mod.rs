pub mod models;

pub use models::{TagReviewId, TagReviewState};

use crate::aggregates::asset::AssetId;
use crate::aggregates::draft::ModelProblem;
use crate::aggregates::tag::TagName;
use crate::aggregates::tenant::TenantId;

/// Tags suggested for an existing asset, which it only gets once a person accepts them.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct TagReview {
    pub id: TagReviewId,
    pub tenant_id: TenantId,
    pub asset_id: AssetId,
    pub state: TagReviewState,
    /// How often suggesting tags was attempted, including any attempt under way.
    pub attempts: u32,
    /// Why the model could not be used at all when it was last asked about this asset.
    pub model_problem: Option<ModelProblem>,
    /// Empty until the review is ready.
    pub tags: Vec<TagName>,
}

impl TagReview {
    /// Whether the last attempt failed and another will follow by itself.
    pub fn is_retrying(&self) -> bool {
        self.state == TagReviewState::Waiting && self.attempts > 0
    }
}
