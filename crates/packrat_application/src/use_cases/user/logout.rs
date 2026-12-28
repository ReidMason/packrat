use packrat_domain::user_session::TokenHash;

use crate::ports::{UserSessionCommandError, UserSessionCommandPort};

pub async fn execute(
    port: &dyn UserSessionCommandPort,
    token: TokenHash,
) -> Result<(), UserSessionCommandError> {
    port.delete_by_token(token).await
}
