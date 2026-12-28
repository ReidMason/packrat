use packrat_application::DraftWithAuthor;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
pub struct AddDraftQuery {
    pub location_id: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct DraftDto {
    pub id: i64,
    pub tenant_id: i64,
    pub added_by: String,
    pub created: String,
    pub location_id: Option<i64>,
    pub edited_fields: Vec<&'static str>,
}

impl From<DraftWithAuthor> for DraftDto {
    fn from(DraftWithAuthor { draft, author }: DraftWithAuthor) -> Self {
        Self {
            id: i64::from(draft.id),
            tenant_id: i64::from(draft.tenant_id),
            added_by: author.as_str().to_string(),
            created: draft.created.to_string(),
            location_id: draft.details.location.map(i64::from),
            edited_fields: draft.details.edited.iter().map(|f| f.as_str()).collect(),
        }
    }
}
