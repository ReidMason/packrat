use packrat_domain::tenant::TenantId;

use crate::ports::{InboxCommandError, TagReviewCommandPort};

pub async fn execute(
    port: &dyn TagReviewCommandPort,
    tenant_id: TenantId,
) -> Result<(), InboxCommandError> {
    port.stop_tag_reviews(tenant_id).await
}
