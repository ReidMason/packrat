use async_trait::async_trait;
use packrat_domain::asset::{AssetDescription, AssetName};
use packrat_domain::draft::{DraftDetails, ModelProblem};
use packrat_domain::photo::Photo;
use packrat_domain::tag::TagName;

use crate::ThingBox;

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum TypedDetailsError {
    Blank,
    TooLong,
}

impl std::fmt::Display for TypedDetailsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Blank => write!(f, "type a name or description first"),
            Self::TooLong => write!(
                f,
                "the name and description are too long to suggest from; the limit is {} characters",
                TypedDetails::MAX_CHARS
            ),
        }
    }
}

impl std::error::Error for TypedDetailsError {}

/// What someone has typed about an asset so far.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct TypedDetails {
    name: String,
    description: String,
}

impl TypedDetails {
    pub const MAX_CHARS: usize = 4000;

    pub fn parse(name: &str, description: &str) -> Result<Self, TypedDetailsError> {
        let (name, description) = (name.trim(), description.trim());
        if name.is_empty() && description.is_empty() {
            return Err(TypedDetailsError::Blank);
        }
        if name.chars().count() + description.chars().count() > Self::MAX_CHARS {
            return Err(TypedDetailsError::TooLong);
        }
        Ok(Self {
            name: name.to_string(),
            description: description.to_string(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum SuggestionSource {
    Photo(Photo),
    Text(TypedDetails),
}

/// Details proposed by a model. Building one drops blank and oversized values, so it is safe to
/// show whatever the model replied.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct SuggestedDetails {
    name: Option<AssetName>,
    description: Option<AssetDescription>,
    tags: Vec<TagName>,
    is_container: bool,
}

impl SuggestedDetails {
    pub const MAX_NAME_CHARS: usize = 200;
    pub const MAX_DESCRIPTION_CHARS: usize = 2000;
    pub const MAX_TAG_CHARS: usize = 50;
    pub const MAX_TAGS: usize = 8;

    pub fn new(
        name: &str,
        description: &str,
        tags: &[impl AsRef<str>],
        is_container: bool,
    ) -> Self {
        let mut kept: Vec<TagName> = Vec::new();
        for tag in tags {
            let Some(tag) = single_line(tag.as_ref(), Self::MAX_TAG_CHARS).map(TagName::from)
            else {
                continue;
            };
            if kept.len() < Self::MAX_TAGS
                && !kept.iter().any(|k| k.normalized() == tag.normalized())
            {
                kept.push(tag);
            }
        }
        Self {
            name: single_line(name, Self::MAX_NAME_CHARS).map(AssetName::from),
            description: AssetDescription::parse(&description.replace('\0', ""))
                .filter(|d| d.as_str().chars().count() <= Self::MAX_DESCRIPTION_CHARS),
            tags: kept,
            is_container,
        }
    }

    /// Replaces each tag that matches a known one with the known spelling.
    pub fn preferring(mut self, known: &[TagName]) -> Self {
        for tag in &mut self.tags {
            if let Some(existing) = known.iter().find(|k| k.normalized() == tag.normalized()) {
                *tag = existing.clone();
            }
        }
        self
    }

    pub fn name(&self) -> Option<&AssetName> {
        self.name.as_ref()
    }

    pub fn description(&self) -> Option<&AssetDescription> {
        self.description.as_ref()
    }

    pub fn tags(&self) -> &[TagName] {
        &self.tags
    }

    pub fn is_container(&self) -> bool {
        self.is_container
    }
}

impl From<SuggestedDetails> for DraftDetails {
    fn from(suggested: SuggestedDetails) -> Self {
        Self {
            name: suggested.name,
            description: suggested.description,
            tags: suggested.tags,
            is_container: suggested.is_container,
            ..Self::default()
        }
    }
}

fn single_line(text: &str, max_chars: usize) -> Option<String> {
    let line = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!line.is_empty() && line.chars().count() <= max_chars).then_some(line)
}

/// The text in these is for logs, not for people using the app.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum DetailSuggestionError {
    TimedOut,
    /// The model server is switched off, asleep or not ready yet.
    Unreachable(String),
    Unavailable(String),
    /// The model server turned Packrat away, which only the host can fix.
    Refused(String),
    InvalidReply(String),
}

impl DetailSuggestionError {
    /// Why the model can't be used for anything, or `None` if only this request failed.
    pub fn model_problem(&self) -> Option<ModelProblem> {
        match self {
            Self::Unreachable(_) => Some(ModelProblem::Unreachable),
            Self::Refused(_) => Some(ModelProblem::Refused),
            Self::TimedOut | Self::Unavailable(_) | Self::InvalidReply(_) => None,
        }
    }
}

impl std::fmt::Display for DetailSuggestionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => write!(f, "the model took too long"),
            Self::Unreachable(msg) => write!(f, "the model server can't be reached: {msg}"),
            Self::Unavailable(msg) => write!(f, "the model is unavailable: {msg}"),
            Self::Refused(msg) => write!(f, "the model server refused the request: {msg}"),
            Self::InvalidReply(msg) => write!(f, "the model sent an unusable reply: {msg}"),
        }
    }
}

impl std::error::Error for DetailSuggestionError {}

#[async_trait]
pub trait DetailSuggestionPort: Send + Sync {
    /// Proposes details for the thing in a photo or described in text. `known_tags` are offered
    /// to the model as preferred tags.
    async fn suggest_details(
        &self,
        source: &SuggestionSource,
        known_tags: &[TagName],
    ) -> Result<SuggestedDetails, DetailSuggestionError>;

    /// Finds each separate thing in an upright photo. Several identical things share one box.
    async fn find_things(&self, photo: &Photo) -> Result<Vec<ThingBox>, DetailSuggestionError>;
}
