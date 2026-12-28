use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;

use crate::ports::{
    DetailSuggestionError, DetailSuggestionPort, SuggestedDetails, SuggestionSource, TagQueryError,
    TagQueryPort,
};

/// Keeps the request small enough for models with a short context.
const MAX_TAGS_SENT: usize = 300;

#[derive(Debug)]
pub enum SuggestDetailsError {
    Tags(TagQueryError),
    Model(DetailSuggestionError),
}

impl std::fmt::Display for SuggestDetailsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tags(err) => write!(f, "{err}"),
            Self::Model(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SuggestDetailsError {}

pub async fn execute(
    model: &dyn DetailSuggestionPort,
    tags: &dyn TagQueryPort,
    tenant_id: TenantId,
    source: &SuggestionSource,
) -> Result<SuggestedDetails, SuggestDetailsError> {
    let known: Vec<TagName> = tags
        .list_tags(tenant_id, None)
        .await
        .map_err(SuggestDetailsError::Tags)?
        .into_iter()
        .map(|tag| tag.name)
        .collect();
    let sent: Vec<TagName> = known
        .iter()
        .filter(|tag| tag.as_str().chars().count() <= SuggestedDetails::MAX_TAG_CHARS)
        .take(MAX_TAGS_SENT)
        .cloned()
        .collect();
    let suggested = model
        .suggest_details(source, &sent)
        .await
        .map_err(SuggestDetailsError::Model)?;
    Ok(suggested.preferring(&known))
}
