use async_trait::async_trait;
use packrat_domain::asset::AssetId;
use packrat_domain::draft::{DraftDetails, DraftEdits, DraftId, DraftRevision, DraftState};
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::ports::AssetCommandError;
use crate::{AssetWithTags, DraftWithAuthor};

#[derive(Debug, PartialEq, Eq)]
pub enum DraftCommandError {
    NotFound,
    NameMissing,
    ChangedMeanwhile,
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
            Self::NameMissing => {
                write!(f, "a draft needs a name before it can be approved")
            }
            Self::ChangedMeanwhile => write!(
                f,
                "this draft changed since you last saw it; check it and approve it again"
            ),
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

/// What a person approves. The default is the draft as it is.
#[derive(Debug, PartialEq, Eq, Copy, Clone, Default)]
pub struct DraftApproval {
    /// Used instead of the draft's own location; `Some(None)` is no location.
    pub location: Option<Option<AssetId>>,
    /// The revision the person saw. Any other is refused.
    pub revision: Option<DraftRevision>,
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
        state: DraftState,
    ) -> Result<DraftWithAuthor, DraftCommandError>;

    /// Applies the edits, and records which fields they changed, as one step. Returns the revision
    /// this made.
    async fn edit_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        edits: DraftEdits,
    ) -> Result<DraftRevision, DraftCommandError>;

    /// Replaces the draft with an asset that has its details, new tags and photo, or changes
    /// nothing. Only one approval of a draft can succeed.
    async fn approve_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        approval: DraftApproval,
    ) -> Result<AssetWithTags, DraftCommandError>;

    /// Puts a failed draft back in the queue with all its attempts, and its details unchanged. Any
    /// other draft is left as it is.
    async fn retry_draft(&self, tenant_id: TenantId, id: DraftId) -> Result<(), DraftCommandError>;

    /// Does the same for every failed draft in the workspace.
    async fn retry_failed_drafts(&self, tenant_id: TenantId) -> Result<(), DraftCommandError>;

    /// Permanently deletes the draft, and its photo once no other draft or asset uses it.
    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), DraftCommandError>;
}
