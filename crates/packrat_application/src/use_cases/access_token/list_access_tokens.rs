use packrat_domain::access_token::AccessToken;
use packrat_domain::user::UserId;

use crate::ports::{AccessTokenQueryError, AccessTokenQueryPort};

pub async fn execute(
    port: &dyn AccessTokenQueryPort,
    user_id: UserId,
) -> Result<Vec<AccessToken>, AccessTokenQueryError> {
    port.list_active_access_tokens(user_id).await
}
