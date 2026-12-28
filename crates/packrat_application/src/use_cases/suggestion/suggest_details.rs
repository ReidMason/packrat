use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;

use crate::ports::{
    DetailSuggestionError, DetailSuggestionPort, DraftQueryPort, InboxQueryError, SuggestedDetails,
    SuggestionSource, TagQueryError, TagQueryPort,
};

#[derive(Debug)]
pub enum SuggestDetailsError {
    Tags(TagQueryError),
    Drafts(InboxQueryError),
    Model(DetailSuggestionError),
}

impl std::fmt::Display for SuggestDetailsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tags(err) => write!(f, "{err}"),
            Self::Drafts(err) => write!(f, "{err}"),
            Self::Model(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SuggestDetailsError {}

/// Uses the spelling of tags already in the workspace, or else in its drafts. The model is never shown
/// those tags, as models copy unrelated ones onto whatever they are describing.
pub async fn execute(
    model: &dyn DetailSuggestionPort,
    tags: &dyn TagQueryPort,
    drafts: &dyn DraftQueryPort,
    tenant_id: TenantId,
    source: &SuggestionSource,
) -> Result<SuggestedDetails, SuggestDetailsError> {
    let existing = tags
        .list_tags(tenant_id, None)
        .await
        .map_err(SuggestDetailsError::Tags)?
        .into_iter()
        .map(|tag| tag.name);
    let proposed = drafts
        .list_drafts(tenant_id)
        .await
        .map_err(SuggestDetailsError::Drafts)?
        .into_iter()
        .flat_map(|found| found.draft.details.tags);
    let known: Vec<TagName> = existing.chain(proposed).collect();
    let suggested = model
        .suggest_details(source)
        .await
        .map_err(SuggestDetailsError::Model)?;
    Ok(suggested.preferring(&known))
}
