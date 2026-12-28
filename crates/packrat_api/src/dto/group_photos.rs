use packrat_application::{AddedPhoto, GroupPhotoWithAuthor};
use packrat_domain::draft::ModelProblem;
use serde::Serialize;

use super::drafts::DraftDto;

#[derive(Debug, Serialize)]
pub struct GroupPhotoDto {
    pub id: i64,
    pub tenant_id: i64,
    pub added_by: String,
    pub created: String,
    /// `waiting`, `processing` or `failed`.
    pub state: &'static str,
    /// Splitting failed, but will be tried again without anyone asking.
    pub retrying: bool,
    /// Why the model can't be used at the moment: `unreachable` or `refused`.
    pub model_problem: Option<&'static str>,
    pub location_id: Option<i64>,
}

impl From<GroupPhotoWithAuthor> for GroupPhotoDto {
    fn from(found: GroupPhotoWithAuthor) -> Self {
        let GroupPhotoWithAuthor {
            group_photo,
            author,
        } = found;
        Self {
            id: group_photo.id.into(),
            tenant_id: group_photo.tenant_id.into(),
            added_by: author.as_str().to_string(),
            created: group_photo.created.to_string(),
            state: group_photo.state.as_str(),
            retrying: group_photo.is_retrying(),
            model_problem: group_photo.model_problem.map(ModelProblem::as_str),
            location_id: group_photo.location.map(i64::from),
        }
    }
}

/// What a photo of several things became. Without a model that is an ordinary draft.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AddedPhotoDto {
    GroupPhoto(GroupPhotoDto),
    Draft(DraftDto),
}

impl From<AddedPhoto> for AddedPhotoDto {
    fn from(added: AddedPhoto) -> Self {
        match added {
            AddedPhoto::GroupPhoto(added) => Self::GroupPhoto(added.into()),
            AddedPhoto::Draft(added) => Self::Draft(added.into()),
        }
    }
}
