use packrat_application::{DraftLocation, DraftWithAuthor};
use packrat_domain::draft::{DraftId, ModelProblem};
use serde::{Deserialize, Serialize};

use super::assets::present;
use super::locations::LocationSuggestionDto;

#[derive(Debug, Deserialize)]
pub struct AddDraftQuery {
    pub location_id: Option<i64>,
    /// The photo shows several things, which should each become a draft.
    #[serde(default)]
    pub several_things: bool,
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

#[derive(Debug, Default, Deserialize)]
pub struct ApproveDraftDto {
    /// Used instead of the draft's own location when given; `null` is no location.
    #[serde(default, deserialize_with = "present")]
    pub location_id: Option<Option<i64>>,
    /// The revision being approved. If given, any other is refused.
    #[serde(default)]
    pub revision: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct EditedDraftDto {
    pub revision: i64,
}

#[derive(Debug, Serialize)]
pub struct DraftDto {
    pub id: i64,
    pub tenant_id: i64,
    pub added_by: String,
    pub created: String,
    /// `waiting`, `processing`, `ready` or `failed`.
    pub state: &'static str,
    /// Suggesting details failed, but will be tried again without anyone asking.
    pub retrying: bool,
    /// Why the model can't be used at the moment: `unreachable` or `refused`.
    pub model_problem: Option<&'static str>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub location_id: Option<i64>,
    pub is_container: bool,
    pub edited_fields: Vec<&'static str>,
    /// Goes up with every change to the details above.
    pub revision: i64,
}

impl From<DraftWithAuthor> for DraftDto {
    fn from(DraftWithAuthor { draft, author }: DraftWithAuthor) -> Self {
        let retrying = draft.is_retrying();
        let details = draft.details;
        Self {
            id: i64::from(draft.id),
            tenant_id: i64::from(draft.tenant_id),
            added_by: author.as_str().to_string(),
            created: draft.created.to_string(),
            state: draft.state.as_str(),
            retrying,
            model_problem: draft.model_problem.map(ModelProblem::as_str),
            name: details.name.map(String::from),
            description: details.description.map(String::from),
            tags: details.tags.into_iter().map(String::from).collect(),
            location_id: details.location.map(i64::from),
            is_container: details.is_container,
            edited_fields: details.edited.iter().map(|f| f.as_str()).collect(),
            revision: draft.revision.into(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LocatedDraftDto {
    pub draft_id: i64,
    #[serde(flatten)]
    pub location: DraftLocationDto,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DraftLocationDto {
    Chosen { id: i64, name: String },
    Suggested(LocationSuggestionDto),
    Unavailable,
    None,
}

impl From<(DraftId, DraftLocation)> for LocatedDraftDto {
    fn from((id, location): (DraftId, DraftLocation)) -> Self {
        let location = match location {
            DraftLocation::Chosen { id, name } => DraftLocationDto::Chosen {
                id: id.into(),
                name: name.into(),
            },
            DraftLocation::Suggested(best) => DraftLocationDto::Suggested(best.into()),
            DraftLocation::Unavailable => DraftLocationDto::Unavailable,
            DraftLocation::None => DraftLocationDto::None,
        };
        Self {
            draft_id: id.into(),
            location,
        }
    }
}
