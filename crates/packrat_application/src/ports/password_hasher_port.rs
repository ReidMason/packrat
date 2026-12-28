use async_trait::async_trait;
use packrat_domain::user::PasswordHash;

/// Hashing is deliberately slow, so implementations must not block the async runtime.
#[async_trait]
pub trait PasswordHasherPort: Send + Sync {
    async fn hash(&self, password: &str) -> Result<PasswordHash, String>;

    async fn verify(&self, password: &str, hash: &PasswordHash) -> Result<bool, String>;
}
