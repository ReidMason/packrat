pub mod models;

pub use models::access_token_id::AccessTokenId;
pub use models::access_token_name::AccessTokenName;
pub use models::access_token_secret::AccessTokenSecret;
pub use models::token_access::TokenAccess;

use crate::asset::AssetTimestamp;
use crate::user::UserId;
use crate::user_session::TokenHash;

#[derive(Debug, Clone)]
pub struct NewAccessToken {
    pub user_id: UserId,
    pub name: AccessTokenName,
    pub token_hash: TokenHash,
    pub access: TokenAccess,
}

#[derive(Debug, Clone)]
pub struct AccessToken {
    pub id: AccessTokenId,
    pub user_id: UserId,
    pub name: AccessTokenName,
    pub access: TokenAccess,
    pub created: AssetTimestamp,
    pub revoked: Option<AssetTimestamp>,
}

impl AccessToken {
    pub fn is_revoked(&self) -> bool {
        self.revoked.is_some()
    }
}
