pub mod models;

pub use models::{
    asset_description::AssetDescription, asset_id::AssetId, asset_name::AssetName,
    asset_timestamp::AssetTimestamp,
};

use crate::aggregates::partial_asset::PartialAsset;
use crate::aggregates::photo::PhotoId;
use crate::aggregates::tag::TagName;
use crate::aggregates::tenant::TenantId;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Asset {
    pub id: AssetId,
    pub tenant_id: TenantId,
    pub name: AssetName,
    pub description: Option<AssetDescription>,
    pub parent: Option<AssetId>,
    pub is_container: bool,
    pub photo: Option<PhotoId>,
    pub created: AssetTimestamp,
    pub deleted: Option<AssetTimestamp>,
}

/// Details of an asset that has not been created yet. Tags are names, as some may not exist yet.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct NewAsset {
    pub name: AssetName,
    pub description: Option<AssetDescription>,
    pub parent: Option<AssetId>,
    pub is_container: bool,
    pub tags: Vec<TagName>,
}

impl NewAsset {
    pub fn into_asset(
        self,
        id: AssetId,
        tenant_id: TenantId,
        photo: Option<PhotoId>,
        created: AssetTimestamp,
    ) -> Asset {
        Asset {
            id,
            tenant_id,
            name: self.name,
            description: self.description,
            parent: self.parent,
            is_container: self.is_container,
            photo,
            created,
            deleted: None,
        }
    }
}

impl Asset {
    pub fn apply_partial(&mut self, changes: PartialAsset) {
        if let Some(name) = changes.name {
            self.name = name;
        }
        if let Some(description) = changes.description {
            self.description = description;
        }
        if let Some(parent) = changes.parent {
            self.parent = parent;
        }
        if let Some(is_container) = changes.is_container {
            self.is_container = is_container;
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted.is_some()
    }

    pub fn mark_as_deleted(&mut self) {
        if self.deleted.is_none() {
            self.deleted = Some(AssetTimestamp::now());
        }
    }
}
