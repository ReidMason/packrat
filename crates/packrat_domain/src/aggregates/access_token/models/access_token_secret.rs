use crate::user_session::TokenHash;

const PREFIX: &str = "packrat_";

/// What the assistant sends. The prefix keeps it from being read as a login session token.
pub struct AccessTokenSecret(String);

impl AccessTokenSecret {
    pub fn generate() -> (Self, TokenHash) {
        let (hash, hex) = TokenHash::generate();
        (Self(format!("{PREFIX}{hex}")), hash)
    }

    /// The stored hash of a presented secret, or `None` if it is not an access token.
    pub fn hash_of(text: &str) -> Option<TokenHash> {
        TokenHash::from_login_token_hex(text.strip_prefix(PREFIX)?)
    }

    pub fn into_string(self) -> String {
        self.0
    }
}
