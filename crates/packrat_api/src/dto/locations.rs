use packrat_application::LocationSuggestion;
use serde::{Deserialize, Serialize};

/// What is known so far about an asset, such as an unsaved form or a draft.
#[derive(Deserialize)]
pub struct SuggestLocationsDto {
    /// Set for an existing asset, so it is not suggested itself or anything inside it.
    #[serde(default)]
    pub asset_id: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Names of existing or new tags. Blank ones are ignored.
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct LocationSuggestionDto {
    pub id: i64,
    pub name: String,
    pub reasons: Vec<String>,
}

impl From<LocationSuggestion> for LocationSuggestionDto {
    fn from(suggestion: LocationSuggestion) -> Self {
        Self {
            id: suggestion.id.into(),
            name: suggestion.name.into(),
            reasons: suggestion.reasons.iter().map(ToString::to_string).collect(),
        }
    }
}
