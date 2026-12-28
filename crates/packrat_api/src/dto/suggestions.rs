use packrat_application::SuggestedDetails;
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
