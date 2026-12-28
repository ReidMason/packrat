use packrat_domain::draft::{Draft, ModelProblem};

use super::get_draft_photo::{self, GetDraftPhotoError};
use crate::ports::{
    DetailSuggestionError, DetailSuggestionPort, DraftQueryPort, PhotoQueryPort, SuggestedDetails,
    SuggestionSource, TagQueryPort,
};
use crate::use_cases::suggestion::suggest_details::{self, SuggestDetailsError};

#[derive(Debug)]
pub enum SuggestForDraftError {
    Photo(GetDraftPhotoError),
    Suggest(SuggestDetailsError),
}

impl SuggestForDraftError {
    /// Why no draft can be filled in, or `None` if only this one failed.
    pub fn model_problem(&self) -> Option<ModelProblem> {
        let Self::Suggest(SuggestDetailsError::Model(err)) = self else {
            return None;
        };
        match err {
            DetailSuggestionError::Unreachable(_) => Some(ModelProblem::Unreachable),
            DetailSuggestionError::Refused(_) => Some(ModelProblem::Refused),
            DetailSuggestionError::TimedOut
            | DetailSuggestionError::Unavailable(_)
            | DetailSuggestionError::InvalidReply(_) => None,
        }
    }
}

impl std::fmt::Display for SuggestForDraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Photo(err) => write!(f, "{err}"),
            Self::Suggest(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SuggestForDraftError {}

/// Proposes details from the draft's photo, or `None` if the draft is gone.
pub async fn execute(
    model: &dyn DetailSuggestionPort,
    tags: &dyn TagQueryPort,
    drafts: &dyn DraftQueryPort,
    photos: &dyn PhotoQueryPort,
    draft: &Draft,
) -> Result<Option<SuggestedDetails>, SuggestForDraftError> {
    let Some(photo) = get_draft_photo::execute(drafts, photos, draft.tenant_id, draft.id)
        .await
        .map_err(SuggestForDraftError::Photo)?
    else {
        return Ok(None);
    };
    suggest_details::execute(
        model,
        tags,
        drafts,
        draft.tenant_id,
        &SuggestionSource::Photo(photo),
        Some(draft.id),
    )
    .await
    .map(Some)
    .map_err(SuggestForDraftError::Suggest)
}
