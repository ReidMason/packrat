use std::sync::Arc;

use packrat_domain::{
    user::Email,
    user_session::{TokenHash, UserSession},
};

use crate::{PasswordHasherPort, UserQueryPort, ports::UserSessionCommandPort};

#[derive(Debug)]
pub struct LoginResponse {
    pub user_id: i64,
    pub token: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginError {
    InvalidCredentials,
    Internal(String),
}

impl std::fmt::Display for LoginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCredentials => write!(f, "Invalid email or password"),
            Self::Internal(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for LoginError {}

pub struct LoginUseCase {
    user_query: Arc<dyn UserQueryPort>,
    session_command: Arc<dyn UserSessionCommandPort>,
    password_hasher: Arc<dyn PasswordHasherPort>,
}

impl LoginUseCase {
    pub fn new(
        user_query: Arc<dyn UserQueryPort>,
        session_command: Arc<dyn UserSessionCommandPort>,
        password_hasher: Arc<dyn PasswordHasherPort>,
    ) -> Self {
        Self {
            user_query,
            session_command,
            password_hasher,
        }
    }

    pub async fn execute(
        &self,
        email: String,
        password: String,
    ) -> Result<LoginResponse, LoginError> {
        let email = Email::from(email);

        let user = self
            .user_query
            .get_user_by_email(&email)
            .await
            .map_err(|err| LoginError::Internal(err.to_string()))?
            .ok_or(LoginError::InvalidCredentials)?;

        let password_matches = self
            .password_hasher
            .verify(&password, &user.password)
            .await
            .map_err(LoginError::Internal)?;
        if !password_matches {
            return Err(LoginError::InvalidCredentials);
        }

        let (token_hash, token) = TokenHash::generate();

        let session = UserSession::new(token_hash, user.id, 24);

        self.session_command
            .save(session)
            .await
            .map_err(|err| LoginError::Internal(err.to_string()))?;

        let login_response = LoginResponse {
            user_id: i64::from(user.id),
            token,
        };

        Ok(login_response)
    }
}
