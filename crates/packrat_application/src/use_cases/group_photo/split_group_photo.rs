use packrat_domain::draft::ModelProblem;
use packrat_domain::group_photo::GroupPhoto;
use packrat_domain::photo::Photo;

use crate::ThingBox;
use crate::ports::{
    DetailSuggestionError, DetailSuggestionPort, PhotoEditError, PhotoEditorPort, PhotoQueryError,
    PhotoQueryPort,
};

/// Stops a confused model from flooding the inbox.
pub const MAX_THINGS: usize = 30;

#[derive(Debug)]
pub enum SplitGroupPhotoError {
    Photo(PhotoQueryError),
    Model(DetailSuggestionError),
    Edit(PhotoEditError),
}

impl SplitGroupPhotoError {
    /// Why no photo can be split, or `None` if only this one failed.
    pub fn model_problem(&self) -> Option<ModelProblem> {
        match self {
            Self::Model(err) => err.model_problem(),
            Self::Photo(_) | Self::Edit(_) => None,
        }
    }
}

impl std::fmt::Display for SplitGroupPhotoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Photo(err) => write!(f, "{err}"),
            Self::Model(err) => write!(f, "{err}"),
            Self::Edit(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SplitGroupPhotoError {}

/// Cuts out a photo of each thing the model finds. Empty if it finds nothing, or if the group photo
/// is gone.
pub async fn execute(
    model: &dyn DetailSuggestionPort,
    photos: &dyn PhotoQueryPort,
    editor: &dyn PhotoEditorPort,
    group_photo: &GroupPhoto,
) -> Result<Vec<Photo>, SplitGroupPhotoError> {
    let photo = photos
        .get_photo(group_photo.tenant_id, group_photo.photo_id)
        .await
        .map_err(SplitGroupPhotoError::Photo)?;
    let Some(photo) = photo else {
        return Ok(vec![]);
    };
    let upright = editor
        .upright(photo.clone())
        .await
        .map_err(SplitGroupPhotoError::Edit)?;
    let things = model
        .find_things(&upright)
        .await
        .map_err(SplitGroupPhotoError::Model)?;
    if things.is_empty() {
        return Ok(vec![]);
    }
    let boxes = things.into_iter().take(MAX_THINGS);
    editor
        .cut_out(photo, boxes.map(ThingBox::with_margin).collect())
        .await
        .map_err(SplitGroupPhotoError::Edit)
}
