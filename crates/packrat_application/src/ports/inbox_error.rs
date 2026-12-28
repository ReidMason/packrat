use crate::ports::AssetCommandError;

#[derive(Debug, PartialEq, Eq)]
pub enum InboxCommandError {
    NotFound,
    NameMissing,
    ChangedMeanwhile,
    LocationNotFound,
    LocationNotAContainer,
    Persist(String),
}

impl std::fmt::Display for InboxCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => {
                write!(f, "draft not found; someone may have already handled it")
            }
            Self::NameMissing => {
                write!(f, "a draft needs a name before it can be approved")
            }
            Self::ChangedMeanwhile => write!(
                f,
                "this draft changed since you last saw it; check it and approve it again"
            ),
            Self::LocationNotFound => {
                write!(f, "location not found; choose another container")
            }
            Self::LocationNotAContainer => {
                write!(f, "that location is not a container; choose another")
            }
            Self::Persist(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for InboxCommandError {}

impl From<AssetCommandError> for InboxCommandError {
    fn from(err: AssetCommandError) -> Self {
        match err {
            AssetCommandError::ParentNotFound | AssetCommandError::ParentInAnotherTenant => {
                Self::LocationNotFound
            }
            AssetCommandError::ParentNotAContainer => Self::LocationNotAContainer,
            err => Self::Persist(err.to_string()),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum InboxQueryError {
    Infrastructure(String),
}

impl std::fmt::Display for InboxQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Infrastructure(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for InboxQueryError {}
