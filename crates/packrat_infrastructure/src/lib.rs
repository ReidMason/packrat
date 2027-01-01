//! Adapters: persistence, APIs, OS. Implements ports from `packrat_application`.

mod chat_api_model;
mod password_hasher;
mod photo_editor;
mod postgres;
mod postgres_access_tokens;
mod postgres_authorization;
mod postgres_drafts;
mod postgres_group_photos;
mod postgres_inbox;
#[cfg(test)]
mod postgres_inbox_testing;
mod postgres_queue;
mod postgres_tag_reviews;
mod postgres_tags;
mod postgres_tenant;
mod postgres_user;
mod postgres_user_session;
mod readiness;
mod timestamp;

pub use chat_api_model::{ChatApiModel, ChatApiSettings};
pub use password_hasher::BlockingPasswordHasher;
pub use photo_editor::BlockingPhotoEditor;
pub use postgres::{
    PostgresAssetCommand, PostgresAssetQuery, connect_pool, ping_database, run_migrations,
};
pub use postgres_access_tokens::PostgresAccessTokens;
pub use postgres_authorization::PostgresAuthorizationQuery;
pub use postgres_inbox::PostgresInbox;
pub use postgres_tags::PostgresTags;
pub use postgres_tenant::{PostgresTenantCommand, PostgresTenantQuery};
pub use postgres_user::{PostgresUserCommand, PostgresUserQuery};
pub use postgres_user_session::{PostgresUserSessionCommand, PostgresUserSessionQuery};
pub use readiness::PostgresReadiness;
