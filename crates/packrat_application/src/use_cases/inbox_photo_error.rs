use crate::ports::{InboxQueryError, PhotoQueryError};

#[derive(Debug)]
pub enum GetInboxPhotoError {
    Inbox(InboxQueryError),
    Photo(PhotoQueryError),
}

impl std::fmt::Display for GetInboxPhotoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inbox(err) => write!(f, "{err}"),
            Self::Photo(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for GetInboxPhotoError {}
