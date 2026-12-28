use async_trait::async_trait;
use packrat_domain::draft::DraftId;
use packrat_domain::tenant::TenantId;

use crate::DraftWithAuthor;
use crate::ports::InboxQueryError;

#[async_trait]
pub trait DraftQueryPort: Send + Sync {
    /// Every draft in the workspace's inbox, oldest first.
    async fn list_drafts(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<DraftWithAuthor>, InboxQueryError>;

    async fn get_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<Option<DraftWithAuthor>, InboxQueryError>;
}
