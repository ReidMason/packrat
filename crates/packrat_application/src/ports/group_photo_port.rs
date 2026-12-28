use async_trait::async_trait;
use packrat_domain::asset::AssetId;
use packrat_domain::group_photo::GroupPhotoId;
use packrat_domain::photo::Photo;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;

use crate::GroupPhotoWithAuthor;
use crate::ports::{InboxCommandError, InboxQueryError};

#[async_trait]
pub trait GroupPhotoCommandPort: Send + Sync {
    /// Stores the photo and a waiting group photo for it, or neither.
    async fn add_group_photo(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        location: Option<AssetId>,
    ) -> Result<GroupPhotoWithAuthor, InboxCommandError>;

    /// Puts a failed group photo back in the queue with all its attempts. Any other is left alone.
    async fn retry_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<(), InboxCommandError>;

    /// Permanently deletes the group photo and its photo.
    async fn discard_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<(), InboxCommandError>;
}

#[async_trait]
pub trait GroupPhotoQueryPort: Send + Sync {
    /// Every group photo in the workspace's inbox, oldest first.
    async fn list_group_photos(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<GroupPhotoWithAuthor>, InboxQueryError>;

    async fn get_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<Option<GroupPhotoWithAuthor>, InboxQueryError>;
}
