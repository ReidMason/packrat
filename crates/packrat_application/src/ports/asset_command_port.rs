use async_trait::async_trait;
use packrat_domain::{
    aggregates::partial_asset::PartialAsset,
    asset::{Asset, AssetId, AssetName},
    tenant::TenantId,
};

#[derive(Debug, PartialEq, Eq)]
pub enum AssetCommandError {
    NotFound,
    ParentNotFound,
    ParentInAnotherTenant,
    ParentInsideAsset,
    HasChildren,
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
            Self::HasChildren => write!(f, "asset has active children"),
            Self::Persist(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for AssetCommandError {}

#[async_trait]
pub trait AssetCommandPort: Send + Sync {
    async fn create_asset(
        &self,
        tenant_id: TenantId,
        name: AssetName,
        parent: Option<AssetId>,
    ) -> Result<Asset, AssetCommandError>;

    async fn update_asset(
        &self,
        tenant_id: TenantId,
        id: AssetId,
        changes: PartialAsset,
    ) -> Result<(), AssetCommandError>;

    async fn delete_asset(&self, tenant_id: TenantId, id: AssetId)
    -> Result<(), AssetCommandError>;
}
