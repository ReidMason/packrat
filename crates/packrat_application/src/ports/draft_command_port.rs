use async_trait::async_trait;
use packrat_domain::draft::{DraftDetails, DraftId};
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::DraftWithAuthor;
use crate::ports::AssetCommandError;

#[derive(Debug, PartialEq, Eq)]
pub enum DraftCommandError {
    NotFound,
    LocationNotFound,
    LocationNotAContainer,
    Persist(String),
}

impl std::fmt::Display for DraftCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => {
                write!(f, "draft not found; someone may have already handled it")
            }
            Self::LocationNotFound => {
                write!(f, "location not found; choose another container")
            }
            Self::LocationNotAContainer => {
                write!(f, "that location is not a container; choose another")
            }
            Self::Persist(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DraftCommandError {}

impl From<AssetCommandError> for DraftCommandError {
    fn from(err: AssetCommandError) -> Self {
        match err {
            AssetCommandError::ParentNotFound | AssetCommandError::ParentInAnotherTenant => {
                Self::LocationNotFound
            }
            AssetCommandError::ParentNotAContainer => Self::LocationNotAContainer,
            err => Self::Persist(err.to_string()),
        }
    }
}

#[async_trait]
pub trait DraftCommandPort: Send + Sync {
    /// Stores the photo and a draft for it, or neither.
    async fn add_draft(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        details: DraftDetails,
    ) -> Result<DraftWithAuthor, DraftCommandError>;

    /// Permanently deletes the draft, and its photo once no other draft uses it.
    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), DraftCommandError>;
}
