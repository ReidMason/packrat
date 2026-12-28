use packrat_application::{AssetImprovements, SuggestedDetails};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct SuggestDetailsDto {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// `null` means the model had nothing usable to propose for that field.
#[derive(Serialize)]
pub struct SuggestedDetailsDto {
    pub name: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub is_container: bool,
}

impl From<SuggestedDetails> for SuggestedDetailsDto {
    fn from(details: SuggestedDetails) -> Self {
        Self {
            name: details.name().map(|name| name.as_str().to_string()),
            description: details.description().map(|d| d.as_str().to_string()),
            tags: details
                .tags()
                .iter()
                .map(|tag| tag.as_str().to_string())
                .collect(),
            is_container: details.is_container(),
        }
    }
}

/// Only holds what would change the asset. `tags` are all missing from it.
#[derive(Serialize)]
pub struct AssetImprovementsDto {
    pub description: Option<String>,
    pub tags: Vec<String>,
}

impl From<AssetImprovements> for AssetImprovementsDto {
    fn from(improvements: AssetImprovements) -> Self {
        Self {
            description: improvements.description.map(String::from),
            tags: improvements
                .new_tags
                .into_iter()
                .map(String::from)
                .collect(),
        }
    }
}
