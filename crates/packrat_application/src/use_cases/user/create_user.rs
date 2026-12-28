use std::sync::Arc;

use packrat_domain::user::{Email, User};

use crate::{PasswordHasherPort, UserCommandError, UserCommandPort, UserQueryPort};

pub const MIN_PASSWORD_LENGTH: usize = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum CreateUserError {
    EmptyEmail,
    InvalidEmail,
    PasswordTooShort,
    DuplicateEmail,
    Internal(String),
}

impl std::fmt::Display for CreateUserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyEmail => write!(f, "email must not be empty"),
            Self::InvalidEmail => write!(f, "email must contain @"),
            Self::PasswordTooShort => write!(
                f,
                "password must be at least {MIN_PASSWORD_LENGTH} characters"
            ),
            Self::DuplicateEmail => write!(f, "email already registered"),
            Self::Internal(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CreateUserError {}

impl From<UserCommandError> for CreateUserError {
    fn from(err: UserCommandError) -> Self {
        match err {
            UserCommandError::DuplicateEmail => Self::DuplicateEmail,
            UserCommandError::Persist(msg) => Self::Internal(msg),
        }
    }
}

pub struct CreateUserUseCase {
    user_command: Arc<dyn UserCommandPort>,
    user_query: Arc<dyn UserQueryPort>,
    password_hasher: Arc<dyn PasswordHasherPort>,
}

impl CreateUserUseCase {
    pub fn new(
        user_command: Arc<dyn UserCommandPort>,
        user_query: Arc<dyn UserQueryPort>,
        password_hasher: Arc<dyn PasswordHasherPort>,
    ) -> Self {
        Self {
            user_command,
            user_query,
            password_hasher,
        }
    }

    pub async fn execute(&self, email: &str, password: &str) -> Result<User, CreateUserError> {
        let email = email.trim();
        if email.is_empty() {
            return Err(CreateUserError::EmptyEmail);
        }
        if !email.contains('@') {
            return Err(CreateUserError::InvalidEmail);
        }
        if password.chars().count() < MIN_PASSWORD_LENGTH {
            return Err(CreateUserError::PasswordTooShort);
        }
        let email = Email::from(email);

        if self
            .user_query
            .get_user_by_email(&email)
            .await
            .map_err(|err| CreateUserError::Internal(err.to_string()))?
            .is_some()
        {
            return Err(CreateUserError::DuplicateEmail);
        }

        let password_hash = self
            .password_hasher
            .hash(password)
            .await
            .map_err(CreateUserError::Internal)?;

        Ok(self.user_command.create_user(email, password_hash).await?)
    }
}
