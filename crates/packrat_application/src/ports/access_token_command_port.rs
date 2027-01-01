use async_trait::async_trait;
use packrat_domain::access_token::{AccessToken, AccessTokenId, NewAccessToken};
use packrat_domain::user::UserId;

#[derive(Debug, PartialEq, Eq)]
pub enum AccessTokenCommandError {
    NotFound,
    Persist(String),
}

impl std::fmt::Display for AccessTokenCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "access token not found"),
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

    /// `NotFound` if the user has no such active token, even if someone else does.
    async fn revoke_access_token(
        &self,
        user_id: UserId,
        id: AccessTokenId,
    ) -> Result<(), AccessTokenCommandError>;
}
