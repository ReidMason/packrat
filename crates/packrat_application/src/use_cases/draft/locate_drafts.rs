use packrat_domain::asset::{AssetId, AssetName};
use packrat_domain::draft::{DraftField, DraftId};
use packrat_domain::tenant::TenantId;

use crate::AssetWithTags;
use crate::location_ranking::{AssetProfile, LocationSuggestion, NewAssetRanking};
use crate::ports::{AssetQueryError, AssetQueryPort, DraftQueryPort, InboxQueryError};

/// Where a draft would go if approved now.
#[derive(Debug, PartialEq, Clone)]
pub enum DraftLocation {
    Chosen {
        id: AssetId,
        name: AssetName,
    },
    /// The best match, as nobody has chosen.
    Suggested(LocationSuggestion),
    /// Someone chose a container that has since been removed or unmarked.
    Unavailable,
    /// Someone chose no location, or nothing matches.
    None,
}

#[derive(Debug)]
pub enum LocateDraftsError {
    Drafts(InboxQueryError),
    Assets(AssetQueryError),
}

impl std::fmt::Display for LocateDraftsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Drafts(err) => write!(f, "{err}"),
            Self::Assets(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for LocateDraftsError {}

/// Finds the location of every draft in the inbox, oldest draft first.
pub async fn execute(
    drafts: &dyn DraftQueryPort,
    assets: &dyn AssetQueryPort,
    tenant_id: TenantId,
) -> Result<Vec<(DraftId, DraftLocation)>, LocateDraftsError> {
    let drafts = drafts
        .list_drafts(tenant_id)
        .await
        .map_err(LocateDraftsError::Drafts)?;
    if drafts.is_empty() {
        return Ok(vec![]);
    }
    let assets = assets
        .list_active_assets(tenant_id)
        .await
        .map_err(LocateDraftsError::Assets)?;
    let ranking = NewAssetRanking::new(&assets);

    Ok(drafts
        .into_iter()
        .map(|found| {
            let details = found.draft.details;
            let location = if details.edited.contains(&DraftField::Location) {
                chosen(details.location, &assets)
            } else {
                let profile = AssetProfile {
                    id: None,
                    name: details.name.map(String::from).unwrap_or_default(),
                    description: details.description,
                    tags: details.tags,
                };
                let best = ranking.rank(&profile).into_iter().next();
                best.map_or(DraftLocation::None, DraftLocation::Suggested)
            };
            (found.draft.id, location)
        })
        .collect())
}

fn chosen(location: Option<AssetId>, assets: &[AssetWithTags]) -> DraftLocation {
    let Some(id) = location else {
        return DraftLocation::None;
    };
    assets
        .iter()
        .find(|a| a.asset.id == id && a.asset.is_container)
        .map_or(DraftLocation::Unavailable, |a| DraftLocation::Chosen {
            id,
            name: a.asset.name.clone(),
        })
}
