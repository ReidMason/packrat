use async_trait::async_trait;
use packrat_domain::asset::AssetId;
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tenant::TenantId;

#[derive(Debug, PartialEq, Eq)]
pub enum TagCommandError {
    AssetNotFound,
    AssetInAnotherTenant,
    TagNotFound,
    Persist(String),
}

impl std::fmt::Display for TagCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AssetNotFound => write!(f, "asset not found"),
            Self::AssetInAnotherTenant => write!(f, "asset belongs to another tenant"),
            Self::TagNotFound => write!(f, "one or more tags not found for this tenant"),
            Self::Persist(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for TagCommandError {}

#[async_trait]
pub trait TagCommandPort: Send + Sync {
    async fn ensure_tag(&self, tenant_id: TenantId, name: TagName) -> Result<Tag, TagCommandError>;

    /// Replaces all tags on the asset with the given set (empty clears tags).
    async fn set_asset_tags(
        &self,
        tenant_id: TenantId,
        asset_id: AssetId,
        tag_ids: Vec<TagId>,
    ) -> Result<(), TagCommandError>;
}
