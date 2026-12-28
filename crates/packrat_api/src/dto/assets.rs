use packrat_application::AssetWithTags;
use serde::{Deserialize, Deserializer, Serialize};

use super::tags::TagDto;

#[derive(serde::Deserialize)]
pub struct CreateAssetDto {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub parent_id: Option<i64>,
    #[serde(default)]
    pub is_container: bool,
    /// Names of existing or new tags.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Omitted fields are unchanged. A `null` `parent_id` moves the asset to the top level, and a
/// `null` or blank `description` clears it.
#[derive(serde::Deserialize)]
pub struct UpdateAssetDto {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub description: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub parent_id: Option<Option<i64>>,
    #[serde(default)]
    pub is_container: Option<bool>,
    /// Names of existing or new tags. The asset keeps the tags it has.
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub expected: ExpectedAssetDto,
}

/// Values the asset must still have, or nothing is saved. Omitted fields are not checked.
#[derive(Default, serde::Deserialize)]
pub struct ExpectedAssetDto {
    #[serde(default, deserialize_with = "present")]
    pub description: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub parent_id: Option<Option<i64>>,
}

pub(super) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(serde::Deserialize)]
pub struct SearchAssetsDto {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub fuzzyname: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Serialize)]
pub struct AssetDto {
    pub id: i64,
    pub tenant_id: i64,
    pub name: String,
    pub description: Option<String>,
    pub parent_id: Option<i64>,
    pub is_container: bool,
    pub has_photo: bool,
    pub created: String,
    pub deleted: Option<String>,
    #[serde(default)]
    pub tags: Vec<TagDto>,
}

impl AssetDto {
    pub fn from_asset_with_tags(e: AssetWithTags) -> Self {
        Self {
            id: i64::from(e.asset.id),
            tenant_id: i64::from(e.asset.tenant_id),
            name: e.asset.name.as_str().to_string(),
            description: e.asset.description.map(String::from),
            parent_id: e.asset.parent.map(i64::from),
            is_container: e.asset.is_container,
            has_photo: e.asset.photo.is_some(),
            created: e.asset.created.to_string(),
            deleted: e.asset.deleted.map(|d| d.to_string()),
            tags: e.tags.into_iter().map(TagDto::from_tag).collect(),
        }
    }
}
