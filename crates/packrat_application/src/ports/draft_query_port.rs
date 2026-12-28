use async_trait::async_trait;
use packrat_domain::draft::DraftId;
use packrat_domain::tenant::TenantId;

use crate::DraftWithAuthor;

#[derive(Debug, PartialEq, Eq)]
pub enum DraftQueryError {
    Infrastructure(String),
}

impl std::fmt::Display for DraftQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Infrastructure(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DraftQueryError {}

#[async_trait]
pub trait DraftQueryPort: Send + Sync {
    /// Every draft in the workspace's inbox, oldest first.
    async fn list_drafts(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<DraftWithAuthor>, DraftQueryError>;

    async fn get_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<Option<DraftWithAuthor>, DraftQueryError>;
}
