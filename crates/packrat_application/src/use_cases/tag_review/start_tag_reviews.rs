use packrat_domain::tag_review::TagReviewState;
use packrat_domain::tenant::TenantId;

use super::list_tag_reviews::missing_tags;
use crate::ports::{
    AssetQueryError, AssetQueryPort, InboxCommandError, InboxQueryError, TagReviewCommandPort,
    TagReviewQueryPort,
};

#[derive(Debug)]
pub enum StartTagReviewsError {
    Reviews(InboxQueryError),
    Assets(AssetQueryError),
    Command(InboxCommandError),
}

impl std::fmt::Display for StartTagReviewsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reviews(err) => write!(f, "{err}"),
            Self::Assets(err) => write!(f, "{err}"),
            Self::Command(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for StartTagReviewsError {}

/// Queues every asset in the workspace, except those with suggested tags still to review.
pub async fn execute(
    commands: &dyn TagReviewCommandPort,
    reviews: &dyn TagReviewQueryPort,
    assets: &dyn AssetQueryPort,
    tenant_id: TenantId,
) -> Result<(), StartTagReviewsError> {
    let found = reviews
        .list_tag_reviews(tenant_id)
        .await
        .map_err(StartTagReviewsError::Reviews)?;
    let assets = assets
        .list_active_assets(tenant_id)
        .await
        .map_err(StartTagReviewsError::Assets)?;
    // Nobody can see these, so they would keep their assets from ever being checked again.
    let settled = found
        .iter()
        .filter(|review| review.state == TagReviewState::Ready)
        .filter(|review| {
            let asset = assets.iter().find(|a| a.asset.id == review.asset_id);
            asset.is_none_or(|asset| missing_tags(review, asset).is_empty())
        });
    for review in settled {
        match commands.dismiss_tag_review(tenant_id, review.id).await {
            Ok(()) | Err(InboxCommandError::NotFound) => {}
            Err(err) => return Err(StartTagReviewsError::Command(err)),
        }
    }
    commands
        .start_tag_reviews(tenant_id)
        .await
        .map_err(StartTagReviewsError::Command)
}
