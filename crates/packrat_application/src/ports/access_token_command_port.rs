use async_trait::async_trait;
use packrat_domain::access_token::{AccessToken, NewAccessToken};

#[derive(Debug, PartialEq, Eq)]
pub enum AccessTokenCommandError {
    Persist(String),
}

impl std::fmt::Display for AccessTokenCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Persist(msg) => write!(f, "access token persistence error: {msg}"),
        }
    }
}

impl std::error::Error for AccessTokenCommandError {}

#[async_trait]
pub trait AccessTokenCommandPort: Send + Sync {
    async fn create_access_token(
        &self,
        token: NewAccessToken,
    ) -> Result<AccessToken, AccessTokenCommandError>;
}
