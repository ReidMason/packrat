use crate::asset::{AssetDescription, AssetId, AssetName};

#[derive(Debug, PartialEq, Eq, Default)]
pub struct PartialAsset {
    pub name: Option<AssetName>,
    pub description: Option<Option<AssetDescription>>,
    pub parent: Option<Option<AssetId>>,
    pub is_container: Option<bool>,
}
