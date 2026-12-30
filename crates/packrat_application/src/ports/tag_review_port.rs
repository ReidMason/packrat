use async_trait::async_trait;
use packrat_domain::tag::TagName;
use packrat_domain::tag_review::{TagReview, TagReviewId};
use packrat_domain::tenant::TenantId;

use crate::ports::{InboxCommandError, InboxQueryError};

#[async_trait]
pub trait TagReviewCommandPort: Send + Sync {
    /// Queues a review for every active asset that has none, and queues failed ones again with all
    /// their attempts. Any other is left alone.
    async fn start_tag_reviews(&self, tenant_id: TenantId) -> Result<(), InboxCommandError>;

    /// Drops every review that is not ready.
    async fn stop_tag_reviews(&self, tenant_id: TenantId) -> Result<(), InboxCommandError>;

    /// Adds the tags to the asset and drops its review, or does neither. Only a ready review can
    /// be accepted.
    async fn accept_tag_review(
        &self,
        tenant_id: TenantId,
        id: TagReviewId,
        tags: Vec<TagName>,
    ) -> Result<(), InboxCommandError>;

    /// Drops the review and leaves the asset as it is.
    async fn dismiss_tag_review(
        &self,
        tenant_id: TenantId,
        id: TagReviewId,
    ) -> Result<(), InboxCommandError>;
}

#[async_trait]
pub trait TagReviewQueryPort: Send + Sync {
    /// Every review in the workspace, oldest first.
    async fn list_tag_reviews(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<TagReview>, InboxQueryError>;
}
