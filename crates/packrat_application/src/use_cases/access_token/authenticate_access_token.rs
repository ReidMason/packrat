use packrat_domain::access_token::{AccessToken, AccessTokenSecret};

use crate::ports::{AccessTokenQueryError, AccessTokenQueryPort};

/// The token the secret belongs to. `None` if it is unknown, revoked or not an access token.
pub async fn execute(
    port: &dyn AccessTokenQueryPort,
    secret: &str,
) -> Result<Option<AccessToken>, AccessTokenQueryError> {
    let Some(hash) = AccessTokenSecret::hash_of(secret) else {
        return Ok(None);
    };
    let token = port.get_access_token_by_hash(&hash).await?;
    Ok(token.filter(|token| !token.is_revoked()))
}
