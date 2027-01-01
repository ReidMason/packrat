use packrat_domain::access_token::{
    AccessToken, AccessTokenName, AccessTokenSecret, NewAccessToken, TokenAccess,
};
use packrat_domain::user::UserId;

use crate::ports::{AccessTokenCommandError, AccessTokenCommandPort};

/// Returns the secret too, as it can't be recovered later.
pub async fn execute(
    port: &dyn AccessTokenCommandPort,
    user_id: UserId,
    name: AccessTokenName,
    access: TokenAccess,
) -> Result<(AccessToken, AccessTokenSecret), AccessTokenCommandError> {
    let (secret, token_hash) = AccessTokenSecret::generate();
    let token = port
        .create_access_token(NewAccessToken {
            user_id,
            name,
            token_hash,
            access,
        })
        .await?;
    Ok((token, secret))
}
