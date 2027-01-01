use async_trait::async_trait;
use packrat_domain::access_token::AccessToken;
use packrat_domain::user_session::TokenHash;

#[derive(Debug, PartialEq, Eq)]
pub enum AccessTokenQueryError {
    Infrastructure(String),
}

impl std::fmt::Display for AccessTokenQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Infrastructure(msg) => write!(f, "database error: {msg}"),
        }
    }
}

impl std::error::Error for AccessTokenQueryError {}

#[async_trait]
pub trait AccessTokenQueryPort: Send + Sync {
    /// Finds revoked tokens too.
    async fn get_access_token_by_hash(
        &self,
        hash: &TokenHash,
    ) -> Result<Option<AccessToken>, AccessTokenQueryError>;
}
