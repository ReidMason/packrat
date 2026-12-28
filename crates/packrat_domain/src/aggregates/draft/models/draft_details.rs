use std::collections::BTreeSet;

use crate::aggregates::asset::AssetId;

/// A detail of a draft that a person can edit.
#[derive(Debug, PartialEq, Eq, Copy, Clone, PartialOrd, Ord)]
pub enum DraftField {
    Location,
}

impl DraftField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Location => "location",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "location" => Some(Self::Location),
            _ => None,
        }
    }
}

/// What is known so far about the asset a draft may become.
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct DraftDetails {
    pub location: Option<AssetId>,
    /// The fields a person chose, including any they chose to leave empty.
    pub edited: BTreeSet<DraftField>,
}

impl DraftDetails {
    /// Details for a new photo, whose location counts as edited if a person gave one.
    pub fn at_upload(location: Option<AssetId>) -> Self {
        Self {
            location,
            edited: location.map(|_| DraftField::Location).into_iter().collect(),
        }
    }
}
