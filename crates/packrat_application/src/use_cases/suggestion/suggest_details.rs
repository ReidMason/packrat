use std::collections::HashSet;

use packrat_domain::draft::DraftId;
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;

use crate::ports::{
    DetailSuggestionError, DetailSuggestionPort, DraftQueryError, DraftQueryPort, SuggestedDetails,
    SuggestionSource, TagQueryError, TagQueryPort,
};

/// Keeps the request small enough for models with a short context.
const MAX_TAGS_SENT: usize = 300;

#[derive(Debug)]
pub enum SuggestDetailsError {
    Tags(TagQueryError),
    Drafts(DraftQueryError),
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

/// Offers the model the workspace's tags, then those proposed by its drafts. `for_draft` is left
/// out, so a draft is not offered its own tags.
pub async fn execute(
    model: &dyn DetailSuggestionPort,
    tags: &dyn TagQueryPort,
    drafts: &dyn DraftQueryPort,
    tenant_id: TenantId,
    source: &SuggestionSource,
    for_draft: Option<DraftId>,
) -> Result<SuggestedDetails, SuggestDetailsError> {
    let mut known: Vec<TagName> = tags
        .list_tags(tenant_id, None)
        .await
        .map_err(SuggestDetailsError::Tags)?
        .into_iter()
        .map(|tag| tag.name)
        .collect();
    let inbox = drafts
        .list_drafts(tenant_id)
        .await
        .map_err(SuggestDetailsError::Drafts)?;
    let mut seen: HashSet<String> = known.iter().map(TagName::normalized).collect();
    known.extend(
        inbox
            .into_iter()
            .filter(|found| Some(found.draft.id) != for_draft)
            .flat_map(|found| found.draft.details.tags)
            .filter(|tag| seen.insert(tag.normalized())),
    );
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
