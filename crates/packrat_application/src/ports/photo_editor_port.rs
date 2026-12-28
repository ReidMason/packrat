use async_trait::async_trait;
use packrat_domain::photo::Photo;

use crate::ThingBox;

/// The photo can't be read, or is too large to work on. Trying again won't help.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct PhotoEditError(pub String);

impl std::fmt::Display for PhotoEditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the photo can't be used: {}", self.0)
    }
}

impl std::error::Error for PhotoEditError {}

#[async_trait]
pub trait PhotoEditorPort: Send + Sync {
    /// The photo the right way up, for a reader that ignores its orientation tag.
    async fn upright(&self, photo: Photo) -> Result<Photo, PhotoEditError>;

    /// Cuts each box out of the photo, in order. The boxes are relative to the upright photo.
    async fn cut_out(
        &self,
        photo: Photo,
        boxes: Vec<ThingBox>,
    ) -> Result<Vec<Photo>, PhotoEditError>;

    /// The upright photo, turned a quarter clockwise.
    async fn rotate(&self, photo: Photo) -> Result<Photo, PhotoEditError>;
}
