use async_trait::async_trait;
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tenant::TenantId;

#[derive(Debug, PartialEq, Eq)]
pub enum PhotoQueryError {
    Infrastructure(String),
}

impl std::fmt::Display for PhotoQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Infrastructure(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for PhotoQueryError {}

#[async_trait]
pub trait PhotoQueryPort: Send + Sync {
    async fn get_photo(
        &self,
        tenant_id: TenantId,
        id: PhotoId,
    ) -> Result<Option<Photo>, PhotoQueryError>;
}
