use packrat_application::{ReadyTagReview, ReviewedTag, TagReviews};
use packrat_domain::draft::ModelProblem;
use serde::{Deserialize, Serialize};

use super::AssetDto;

#[derive(Serialize)]
pub struct ReviewedTagDto {
    pub name: String,
    /// The workspace does not have this tag yet.
    pub is_new: bool,
}

impl From<ReviewedTag> for ReviewedTagDto {
    fn from(tag: ReviewedTag) -> Self {
        Self {
            name: tag.name.into(),
            is_new: tag.is_new,
        }
    }
}

#[derive(Serialize)]
pub struct TagReviewDto {
    pub id: i64,
    pub asset: AssetDto,
    /// All missing from the asset.
    pub tags: Vec<ReviewedTagDto>,
}

impl From<ReadyTagReview> for TagReviewDto {
    fn from(review: ReadyTagReview) -> Self {
        Self {
            id: review.id.into(),
            asset: AssetDto::from_asset_with_tags(review.asset),
            tags: review.tags.into_iter().map(ReviewedTagDto::from).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct TagReviewsDto {
    /// Assets the model still has to look at, including those being retried.
    pub waiting: usize,
    /// Assets that failed, but will be tried again without anyone asking.
    pub retrying: usize,
    pub failed: usize,
    /// Why the model can't be used at the moment: `unreachable` or `refused`.
    pub model_problem: Option<&'static str>,
    pub ready: Vec<TagReviewDto>,
}

impl From<TagReviews> for TagReviewsDto {
    fn from(reviews: TagReviews) -> Self {
        Self {
            waiting: reviews.waiting,
            retrying: reviews.retrying,
            failed: reviews.failed,
            model_problem: reviews.model_problem.map(ModelProblem::as_str),
            ready: reviews.ready.into_iter().map(TagReviewDto::from).collect(),
        }
    }
}

#[derive(Deserialize)]
pub struct AcceptTagReviewDto {
    /// The names of the tags to add. Suggested tags left out are dismissed.
    pub tags: Vec<String>,
}
