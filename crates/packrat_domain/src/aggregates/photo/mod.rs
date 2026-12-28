pub mod models;

pub use models::{PhotoFormat, PhotoId};

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum PhotoError {
    UnsupportedFormat,
    TooLarge,
}

impl std::fmt::Display for PhotoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedFormat => {
                write!(f, "unsupported photo type; use a JPEG, PNG or WebP image")
            }
            Self::TooLarge => write!(
                f,
                "photo is too large; the limit is {} MB",
                Photo::MAX_BYTES / (1024 * 1024)
            ),
        }
    }
}

impl std::error::Error for PhotoError {}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Photo {
    format: PhotoFormat,
    bytes: Vec<u8>,
}

impl Photo {
    pub const MAX_BYTES: usize = 5 * 1024 * 1024;

    /// Checks the size and type of a photo someone has sent.
    pub fn parse(bytes: Vec<u8>) -> Result<Self, PhotoError> {
        if bytes.len() > Self::MAX_BYTES {
            return Err(PhotoError::TooLarge);
        }
        let format = PhotoFormat::detect(&bytes).ok_or(PhotoError::UnsupportedFormat)?;
        Ok(Self { format, bytes })
    }

    /// Rebuilds a stored photo, which was checked when it was first sent.
    pub fn from_stored(format: PhotoFormat, bytes: Vec<u8>) -> Self {
        Self { format, bytes }
    }

    pub fn format(&self) -> PhotoFormat {
        self.format
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}
