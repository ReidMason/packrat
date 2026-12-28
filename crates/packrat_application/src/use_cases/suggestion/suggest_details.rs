use std::collections::HashSet;

use packrat_domain::draft::DraftId;
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;

use crate::ports::{
    DetailSuggestionError, DetailSuggestionPort, DraftQueryPort, InboxQueryError, SuggestedDetails,
    SuggestionSource, TagQueryError, TagQueryPort,
};

/// Keeps the request small enough for models with a short context.
const MAX_TAGS_SENT: usize = 300;
const KEPT_FOR_DRAFT_TAGS: usize = 50;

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
    let existing: Vec<TagName> = tags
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
    let mut seen: HashSet<String> = existing.iter().map(TagName::normalized).collect();
    let proposed: Vec<TagName> = inbox
        .into_iter()
        .filter(|found| Some(found.draft.id) != for_draft)
        .flat_map(|found| found.draft.details.tags)
        .filter(|tag| seen.insert(tag.normalized()))
        .collect();
    let sent = tags_to_send(&existing, &proposed);
    let suggested = model
        .suggest_details(source, &sent)
        .await
        .map_err(SuggestDetailsError::Model)?;
    Ok(suggested.preferring(&[existing, proposed].concat()))
}

fn tags_to_send(existing: &[TagName], proposed: &[TagName]) -> Vec<TagName> {
    let short = |tag: &&TagName| tag.as_str().chars().count() <= SuggestedDetails::MAX_TAG_CHARS;
    let kept = proposed
        .iter()
        .filter(short)
        .count()
        .min(KEPT_FOR_DRAFT_TAGS);
    let existing = existing.iter().filter(short).take(MAX_TAGS_SENT - kept);
    existing
        .chain(proposed.iter().filter(short))
        .take(MAX_TAGS_SENT)
        .cloned()
        .collect()
}
