use packrat_application::DraftWithAuthor;
use serde::{Deserialize, Serialize};

use super::assets::present;

#[derive(Debug, Deserialize)]
pub struct AddDraftQuery {
    pub location_id: Option<i64>,
}

/// Omitted fields are unchanged. A `null` or blank field is cleared, which counts as an edit.
#[derive(Debug, Deserialize)]
pub struct EditDraftDto {
    #[serde(default, deserialize_with = "present")]
    pub name: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub description: Option<Option<String>>,
    /// Names of existing or new tags.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    pub location_id: Option<Option<i64>>,
    #[serde(default)]
    pub is_container: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct DraftDto {
    pub id: i64,
    pub tenant_id: i64,
    pub added_by: String,
    pub created: String,
    /// `waiting`, `processing`, `ready` or `failed`.
    pub state: &'static str,
    pub name: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub location_id: Option<i64>,
    pub is_container: bool,
    pub edited_fields: Vec<&'static str>,
}

impl From<DraftWithAuthor> for DraftDto {
    fn from(DraftWithAuthor { draft, author }: DraftWithAuthor) -> Self {
        let details = draft.details;
        Self {
            id: i64::from(draft.id),
            tenant_id: i64::from(draft.tenant_id),
            added_by: author.as_str().to_string(),
            created: draft.created.to_string(),
            state: draft.state.as_str(),
            name: details.name.map(String::from),
            description: details.description.map(String::from),
            tags: details.tags.into_iter().map(String::from).collect(),
            location_id: details.location.map(i64::from),
            is_container: details.is_container,
            edited_fields: details.edited.iter().map(|f| f.as_str()).collect(),
        }
    }
}
