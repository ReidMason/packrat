use async_trait::async_trait;
use packrat_domain::draft::DraftId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::DraftWithAuthor;

#[derive(Debug, PartialEq, Eq)]
pub enum DraftCommandError {
    NotFound,
    Persist(String),
}

impl std::fmt::Display for DraftCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => {
                write!(f, "draft not found; someone may have already handled it")
            }
            Self::Persist(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DraftCommandError {}

#[async_trait]
pub trait DraftCommandPort: Send + Sync {
    /// Stores the photo and a draft for it, or neither.
    async fn add_draft(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
    ) -> Result<DraftWithAuthor, DraftCommandError>;

    /// Permanently deletes the draft, and its photo once no other draft uses it.
    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), DraftCommandError>;
}
