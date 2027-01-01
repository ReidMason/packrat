use crate::asset::{AssetDescription, AssetId, AssetName};
use crate::tag::TagName;

/// Changes to an asset, saved together or not at all.
#[derive(Debug, PartialEq, Eq, Default)]
pub struct PartialAsset {
    pub name: Option<AssetName>,
    pub description: Option<Option<AssetDescription>>,
    pub parent: Option<Option<AssetId>>,
    pub is_container: Option<bool>,
    /// Tags to add to the ones the asset has. Some may not exist yet.
    pub add_tags: Vec<TagName>,
    /// Tags to take off the asset, if it has them. One that is also added stays.
    pub remove_tags: Vec<TagName>,
    pub expected: ExpectedAsset,
}

/// What an asset must still look like for changes to be saved. `None` allows any value.
#[derive(Debug, PartialEq, Eq, Default)]
pub struct ExpectedAsset {
    pub description: Option<Option<AssetDescription>>,
    pub parent: Option<Option<AssetId>>,
}

impl ExpectedAsset {
    pub fn matches(&self, description: &Option<AssetDescription>, parent: Option<AssetId>) -> bool {
        self.description.as_ref().is_none_or(|d| d == description)
            && self.parent.is_none_or(|p| p == parent)
    }
}
