use async_trait::async_trait;
use packrat_domain::asset::AssetId;
use packrat_domain::draft::{DraftDetails, DraftEdits, DraftId, DraftRevision, DraftState};
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::ports::InboxCommandError;
use crate::{AssetWithTags, DraftWithAuthor};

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
    ) -> Result<DraftWithAuthor, InboxCommandError>;

    /// Applies the edits, and records which fields they changed, as one step. Returns the revision
    /// this made.
    async fn edit_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        edits: DraftEdits,
    ) -> Result<DraftRevision, InboxCommandError>;

    /// Replaces the draft with an asset that has its details, new tags and photo, or changes
    /// nothing. Only one approval of a draft can succeed.
    async fn approve_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        approval: DraftApproval,
    ) -> Result<AssetWithTags, InboxCommandError>;

    /// Replaces the draft's photo with an edited one, unless it is no longer the one `seen`.
    async fn replace_draft_photo(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        seen: &Photo,
        edited: Photo,
    ) -> Result<(), InboxCommandError>;

    /// Puts a failed draft back in the queue with all its attempts, and its details unchanged. Any
    /// other draft is left as it is.
    async fn retry_draft(&self, tenant_id: TenantId, id: DraftId) -> Result<(), InboxCommandError>;

    /// Permanently deletes the draft, and its photo once no other draft or asset uses it.
    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), InboxCommandError>;
}
