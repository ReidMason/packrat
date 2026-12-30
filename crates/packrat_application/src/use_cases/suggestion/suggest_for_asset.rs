use packrat_domain::asset::{AssetDescription, AssetId};
use packrat_domain::draft::ModelProblem;
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;

use super::suggest_details::{SuggestDetailsError, execute as suggest_details};
use crate::ports::{
    AssetQueryError, AssetQueryPort, DetailSuggestionPort, DraftQueryPort, PhotoQueryError,
    PhotoQueryPort, SuggestionSource, TagQueryPort, TypedDetails, TypedDetailsError,
};

/// What a model would change about an asset. Tags are only ever added.
#[derive(Debug, PartialEq, Eq)]
pub struct AssetImprovements {
    pub description: Option<AssetDescription>,
    pub new_tags: Vec<TagName>,
}

#[derive(Debug)]
pub enum SuggestForAssetError {
    NotFound,
    Asset(AssetQueryError),
    Photo(PhotoQueryError),
    Text(TypedDetailsError),
    Details(SuggestDetailsError),
}

impl SuggestForAssetError {
    /// Why the model can't be used for any asset, or `None` if only this one failed.
    pub fn model_problem(&self) -> Option<ModelProblem> {
        let Self::Details(SuggestDetailsError::Model(err)) = self else {
            return None;
        };
        err.model_problem()
    }
}

impl std::fmt::Display for SuggestForAssetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "asset not found"),
            Self::Asset(err) => write!(f, "{err}"),
            Self::Photo(err) => write!(f, "{err}"),
            Self::Text(err) => write!(f, "{err}"),
            Self::Details(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SuggestForAssetError {}

/// Uses the asset's photo if it has one, and its name and description otherwise. Saves nothing.
pub async fn execute(
    model: &dyn DetailSuggestionPort,
    assets: &dyn AssetQueryPort,
    photos: &dyn PhotoQueryPort,
    tags: &dyn TagQueryPort,
    drafts: &dyn DraftQueryPort,
    tenant_id: TenantId,
    id: AssetId,
) -> Result<AssetImprovements, SuggestForAssetError> {
    let found = assets
        .get_asset_by_id(tenant_id, id)
        .await
        .map_err(SuggestForAssetError::Asset)?
        .filter(|found| !found.asset.is_deleted())
        .ok_or(SuggestForAssetError::NotFound)?;
    let asset = found.asset;

    let photo = match asset.photo {
        Some(photo_id) => photos
            .get_photo(tenant_id, photo_id)
            .await
            .map_err(SuggestForAssetError::Photo)?,
        None => None,
    };
    let source = match photo {
        Some(photo) => SuggestionSource::Photo(photo),
        None => {
            let description = asset.description.as_ref().map_or("", |d| d.as_str());
            TypedDetails::parse(asset.name.as_str(), description)
                .map(SuggestionSource::Text)
                .map_err(SuggestForAssetError::Text)?
        }
    };

    let suggested = suggest_details(model, tags, drafts, tenant_id, &source)
        .await
        .map_err(SuggestForAssetError::Details)?;
    let has_tag = |name: &TagName| {
        let mut current = found.tags.iter();
        current.any(|tag| tag.name.normalized() == name.normalized())
    };
    Ok(AssetImprovements {
        description: suggested
            .description()
            .filter(|&description| Some(description) != asset.description.as_ref())
            .cloned(),
        new_tags: suggested
            .tags()
            .iter()
            .filter(|name| !has_tag(name))
            .cloned()
            .collect(),
    })
}
