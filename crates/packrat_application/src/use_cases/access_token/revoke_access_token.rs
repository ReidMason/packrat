use packrat_domain::access_token::AccessTokenId;
use packrat_domain::user::UserId;

use crate::ports::{AccessTokenCommandError, AccessTokenCommandPort};

pub async fn execute(
    port: &dyn AccessTokenCommandPort,
    user_id: UserId,
    id: AccessTokenId,
) -> Result<(), AccessTokenCommandError> {
    port.revoke_access_token(user_id, id).await
}
