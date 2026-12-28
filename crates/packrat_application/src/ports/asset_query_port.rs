use async_trait::async_trait;
use packrat_domain::asset::AssetId;
use packrat_domain::tenant::TenantId;

use super::asset_search_query::AssetSearchQuery;
use crate::asset_with_tags::AssetWithTags;

#[derive(Debug, PartialEq, Eq)]
pub enum AssetQueryError {
    Infrastructure(String),
}

impl std::fmt::Display for AssetQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Infrastructure(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for AssetQueryError {}

#[async_trait]
pub trait AssetQueryPort: Send + Sync {
    async fn get_asset_by_id(
        &self,
        tenant_id: TenantId,
        id: AssetId,
    ) -> Result<Option<AssetWithTags>, AssetQueryError>;

    async fn list_active_assets(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError>;

    async fn search_assets(
        &self,
        tenant_id: TenantId,
        query: &AssetSearchQuery,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError>;

    async fn list_child_assets(
        &self,
        tenant_id: TenantId,
        parent_id: AssetId,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError>;
}
