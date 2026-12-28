use std::collections::BTreeSet;

use crate::aggregates::asset::{AssetDescription, AssetId, AssetName, NewAsset};
use crate::aggregates::tag::TagName;

/// A detail of a draft that a person can edit.
#[derive(Debug, PartialEq, Eq, Copy, Clone, PartialOrd, Ord)]
pub enum DraftField {
    Name,
    Description,
    Tags,
    Location,
    IsContainer,
}

impl DraftField {
    const ALL: [Self; 5] = [
        Self::Name,
        Self::Description,
        Self::Tags,
        Self::Location,
        Self::IsContainer,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Description => "description",
            Self::Tags => "tags",
            Self::Location => "location",
            Self::IsContainer => "is_container",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.as_str() == name)
    }
}

/// What is known so far about the asset a draft may become. Tags are names, as some may not
/// exist yet.
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct DraftDetails {
    pub name: Option<AssetName>,
    pub description: Option<AssetDescription>,
    pub tags: Vec<TagName>,
    pub location: Option<AssetId>,
    pub is_container: bool,
    /// The fields a person chose, including any they chose to leave empty.
    pub edited: BTreeSet<DraftField>,
}

/// Changes a person made to a draft. `None` leaves a field alone; `Some(None)` clears it.
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct DraftEdits {
    pub name: Option<Option<AssetName>>,
    pub description: Option<Option<AssetDescription>>,
    pub tags: Option<Vec<TagName>>,
    pub location: Option<Option<AssetId>>,
    pub is_container: Option<bool>,
}

impl DraftDetails {
    /// Details for a new photo, whose location counts as edited if a person gave one.
    pub fn at_upload(location: Option<AssetId>) -> Self {
        let mut details = Self::default();
        details.edit(DraftEdits {
            location: location.map(Some),
            ..Default::default()
        });
        details
    }

    /// Applies the changes and records each changed field as edited.
    pub fn edit(&mut self, edits: DraftEdits) {
        if let Some(name) = edits.name {
            self.name = name;
            self.edited.insert(DraftField::Name);
        }
        if let Some(description) = edits.description {
            self.description = description;
            self.edited.insert(DraftField::Description);
        }
        if let Some(tags) = edits.tags {
            self.tags = tags;
            self.edited.insert(DraftField::Tags);
        }
        if let Some(location) = edits.location {
            self.location = location;
            self.edited.insert(DraftField::Location);
        }
        if let Some(is_container) = edits.is_container {
            self.is_container = is_container;
            self.edited.insert(DraftField::IsContainer);
        }
    }

    /// Takes suggested details for the fields nobody has edited. Never takes a location.
    pub fn fill_unedited(&mut self, suggested: Self) {
        let edited = &self.edited;
        if !edited.contains(&DraftField::Name) {
            self.name = suggested.name;
        }
        if !edited.contains(&DraftField::Description) {
            self.description = suggested.description;
        }
        if !edited.contains(&DraftField::Tags) {
            self.tags = suggested.tags;
        }
        if !edited.contains(&DraftField::IsContainer) {
            self.is_container = suggested.is_container;
        }
    }

    /// The asset these details describe, or `None` while they have no name.
    pub fn into_new_asset(self) -> Option<NewAsset> {
        Some(NewAsset {
            name: self.name?,
            description: self.description,
            parent: self.location,
            is_container: self.is_container,
            tags: self.tags,
        })
    }
}
