use std::collections::{HashMap, HashSet};

use packrat_domain::draft::ModelProblem;
use packrat_domain::tag::TagName;
use packrat_domain::tag_review::{TagReview, TagReviewId, TagReviewState};
use packrat_domain::tenant::TenantId;

use crate::AssetWithTags;
use crate::ports::{
    AssetQueryError, AssetQueryPort, InboxQueryError, TagQueryError, TagQueryPort,
    TagReviewQueryPort,
};

#[derive(Debug, PartialEq, Eq)]
pub struct ReviewedTag {
    pub name: TagName,
    /// The workspace does not have this tag yet.
    pub is_new: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReadyTagReview {
    pub id: TagReviewId,
    pub asset: AssetWithTags,
    /// Never empty, and all missing from the asset.
    pub tags: Vec<ReviewedTag>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TagReviews {
    /// How many assets the model still has to look at, including those it is retrying.
    pub waiting: usize,
    /// How many failed, but will be tried again without anyone asking.
    pub retrying: usize,
    pub failed: usize,
    pub model_problem: Option<ModelProblem>,
    pub ready: Vec<ReadyTagReview>,
}

#[derive(Debug)]
pub enum ListTagReviewsError {
    Reviews(InboxQueryError),
    Assets(AssetQueryError),
    Tags(TagQueryError),
}

impl std::fmt::Display for ListTagReviewsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reviews(err) => write!(f, "{err}"),
            Self::Assets(err) => write!(f, "{err}"),
            Self::Tags(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ListTagReviewsError {}

/// The suggested tags that the asset has not been given since.
pub(super) fn missing_tags(review: &TagReview, asset: &AssetWithTags) -> Vec<TagName> {
    let current: HashSet<String> = asset.tags.iter().map(|t| t.name.normalized()).collect();
    let suggested = review.tags.iter();
    suggested
        .filter(|name| !current.contains(&name.normalized()))
        .cloned()
        .collect()
}

pub async fn execute(
    reviews: &dyn TagReviewQueryPort,
    assets: &dyn AssetQueryPort,
    tags: &dyn TagQueryPort,
    tenant_id: TenantId,
) -> Result<TagReviews, ListTagReviewsError> {
    let found = reviews
        .list_tag_reviews(tenant_id)
        .await
        .map_err(ListTagReviewsError::Reviews)?;
    if found.is_empty() {
        return Ok(TagReviews::default());
    }
    let mut assets: HashMap<i64, AssetWithTags> = assets
        .list_active_assets(tenant_id)
        .await
        .map_err(ListTagReviewsError::Assets)?
        .into_iter()
        .map(|found| (found.asset.id.into(), found))
        .collect();
    let known: HashSet<String> = tags
        .list_tags(tenant_id, None)
        .await
        .map_err(ListTagReviewsError::Tags)?
        .into_iter()
        .map(|tag| tag.name.normalized())
        .collect();

    let mut listed = TagReviews::default();
    for review in found {
        let Some(asset) = assets.remove(&review.asset_id.into()) else {
            continue;
        };
        listed.model_problem = listed.model_problem.or(review.model_problem);
        listed.retrying += usize::from(review.is_retrying());
        match review.state {
            TagReviewState::Waiting | TagReviewState::Processing => listed.waiting += 1,
            TagReviewState::Failed => listed.failed += 1,
            TagReviewState::Ready => {
                let tags: Vec<ReviewedTag> = missing_tags(&review, &asset)
                    .into_iter()
                    .map(|name| ReviewedTag {
                        is_new: !known.contains(&name.normalized()),
                        name,
                    })
                    .collect();
                if !tags.is_empty() {
                    listed.ready.push(ReadyTagReview {
                        id: review.id,
                        asset,
                        tags,
                    });
                }
            }
        }
    }
    Ok(listed)
}
