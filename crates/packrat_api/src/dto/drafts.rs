use packrat_application::DraftWithAuthor;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct DraftDto {
    pub id: i64,
    pub tenant_id: i64,
    pub added_by: String,
    pub created: String,
}

impl From<DraftWithAuthor> for DraftDto {
    fn from(DraftWithAuthor { draft, author }: DraftWithAuthor) -> Self {
        Self {
            id: i64::from(draft.id),
            tenant_id: i64::from(draft.tenant_id),
            added_by: author.as_str().to_string(),
            created: draft.created.to_string(),
        }
    }
}
