use packrat_domain::access_token::{AccessToken, AccessTokenSecret, TokenAccess};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum TokenAccessDto {
    View,
    ViewAndEdit,
}

impl From<TokenAccess> for TokenAccessDto {
    fn from(access: TokenAccess) -> Self {
        match access {
            TokenAccess::View => Self::View,
            TokenAccess::ViewAndEdit => Self::ViewAndEdit,
        }
    }
}

impl From<TokenAccessDto> for TokenAccess {
    fn from(access: TokenAccessDto) -> Self {
        match access {
            TokenAccessDto::View => Self::View,
            TokenAccessDto::ViewAndEdit => Self::ViewAndEdit,
        }
    }
}

#[derive(Deserialize)]
pub struct CreateAccessTokenDto {
    pub name: String,
    pub access: TokenAccessDto,
}

#[derive(Serialize)]
pub struct AccessTokenDto {
    pub id: i64,
    pub name: String,
    pub access: TokenAccessDto,
    pub created: String,
}

impl AccessTokenDto {
    pub fn from_access_token(token: AccessToken) -> Self {
        Self {
            id: i64::from(token.id),
            name: token.name.as_str().to_string(),
            access: token.access.into(),
            created: token.created.to_string(),
        }
    }
}

#[derive(Serialize)]
pub struct CreatedAccessTokenDto {
    #[serde(flatten)]
    pub token: AccessTokenDto,
    pub secret: String,
}

impl CreatedAccessTokenDto {
    pub fn new(token: AccessToken, secret: AccessTokenSecret) -> Self {
        Self {
            token: AccessTokenDto::from_access_token(token),
            secret: secret.into_string(),
        }
    }
}
