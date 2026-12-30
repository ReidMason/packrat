use packrat_domain::tag::TagName;
use packrat_domain::tag_review::TagReviewId;
use packrat_domain::tenant::TenantId;

use crate::ports::{InboxCommandError, TagReviewCommandPort};

pub async fn execute(
    port: &dyn TagReviewCommandPort,
    tenant_id: TenantId,
    id: TagReviewId,
    tags: Vec<TagName>,
) -> Result<(), InboxCommandError> {
    port.accept_tag_review(tenant_id, id, tags).await
}
