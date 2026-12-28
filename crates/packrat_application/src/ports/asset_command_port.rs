use async_trait::async_trait;
use packrat_domain::{
    aggregates::partial_asset::PartialAsset,
    asset::{AssetId, NewAsset},
    photo::Photo,
    tenant::TenantId,
};

use crate::asset_with_tags::AssetWithTags;

#[derive(Debug, PartialEq, Eq)]
pub enum AssetCommandError {
    NotFound,
    ParentNotFound,
    ParentInAnotherTenant,
    ParentInsideAsset,
    ParentNotAContainer,
    ContainerNotEmpty,
    HasChildren,
    ChangedMeanwhile,
    Persist(String),
}

impl std::fmt::Display for AssetCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "asset not found"),
            Self::ParentNotFound => write!(f, "parent asset not found"),
            Self::ParentInAnotherTenant => write!(f, "parent asset belongs to another tenant"),
            Self::ParentInsideAsset => {
                write!(f, "an asset can't be moved under itself or its descendants")
            }
            Self::ParentNotAContainer => write!(f, "only a container can hold other assets"),
            Self::ContainerNotEmpty => {
                write!(f, "a container that still holds assets can't be unmarked")
            }
            Self::HasChildren => write!(f, "asset has active children"),
            Self::ChangedMeanwhile => write!(
                f,
                "someone changed this asset meanwhile; check its details and save again"
            ),
            Self::Persist(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for AssetCommandError {}

#[async_trait]
pub trait AssetCommandPort: Send + Sync {
    /// Creates the asset, and any of its tags the workspace does not have yet, or nothing at all.
    async fn create_asset(
        &self,
        tenant_id: TenantId,
        new_asset: NewAsset,
    ) -> Result<AssetWithTags, AssetCommandError>;

    /// Applies every change, creating missing tags, or none of them.
    async fn update_asset(
        &self,
        tenant_id: TenantId,
        id: AssetId,
        changes: PartialAsset,
    ) -> Result<(), AssetCommandError>;

    /// Replaces the asset's photo, or removes it if there is no new one. The old photo is deleted
    /// unless something else uses it.
    async fn set_asset_photo(
        &self,
        tenant_id: TenantId,
        id: AssetId,
        photo: Option<Photo>,
    ) -> Result<(), AssetCommandError>;

    async fn delete_asset(&self, tenant_id: TenantId, id: AssetId)
    -> Result<(), AssetCommandError>;
}
