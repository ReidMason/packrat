use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use sqlx::PgPool;

use packrat_application::{
    AccessTokenCommandError, AccessTokenCommandPort, AccessTokenQueryError, AccessTokenQueryPort,
};
use packrat_domain::access_token::{
    AccessToken, AccessTokenId, AccessTokenName, NewAccessToken, TokenAccess,
};
use packrat_domain::user::UserId;
use packrat_domain::user_session::TokenHash;

use crate::timestamp::from_db;

pub struct PostgresAccessTokens {
    pool: PgPool,
}

impl PostgresAccessTokens {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn slugs(access: TokenAccess) -> Vec<&'static str> {
    access.permissions().iter().map(|p| p.as_str()).collect()
}

fn access_from_slugs(stored: &[String]) -> Option<TokenAccess> {
    TokenAccess::ALL
        .into_iter()
        .find(|access| slugs(*access) == stored)
}

struct AccessTokenRow {
    id: i64,
    user_id: i64,
    name: String,
    permissions: Vec<String>,
    created: Timestamp,
    revoked: Option<Timestamp>,
}

impl TryFrom<AccessTokenRow> for AccessToken {
    type Error = AccessTokenQueryError;

    fn try_from(row: AccessTokenRow) -> Result<Self, Self::Error> {
        let invalid = |what: &str| {
            let id = row.id;
            AccessTokenQueryError::Infrastructure(format!("access token {id} has invalid {what}"))
        };
        Ok(Self {
            id: AccessTokenId::from(row.id),
            user_id: UserId::from(row.user_id),
            name: AccessTokenName::parse(&row.name).ok_or_else(|| invalid("name"))?,
            access: access_from_slugs(&row.permissions).ok_or_else(|| invalid("permissions"))?,
            created: from_db(row.created),
            revoked: row.revoked.map(from_db),
        })
    }
}

#[async_trait]
impl AccessTokenCommandPort for PostgresAccessTokens {
    async fn create_access_token(
        &self,
        token: NewAccessToken,
    ) -> Result<AccessToken, AccessTokenCommandError> {
        let row = sqlx::query!(
            r#"
            INSERT INTO access_tokens (user_id, name, token_hash, permissions)
            VALUES ($1, $2, $3, $4)
            RETURNING id, created AS "created: Timestamp"
            "#,
            i64::from(token.user_id),
            token.name.as_str(),
            token.token_hash.as_bytes(),
            &slugs(token.access) as &[&str],
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AccessTokenCommandError::Persist(e.to_string()))?;

        Ok(AccessToken {
            id: AccessTokenId::from(row.id),
            user_id: token.user_id,
            name: token.name,
            access: token.access,
            created: from_db(row.created),
            revoked: None,
        })
    }

    async fn revoke_access_token(
        &self,
        user_id: UserId,
        id: AccessTokenId,
    ) -> Result<(), AccessTokenCommandError> {
        let result = sqlx::query!(
            r#"
            UPDATE access_tokens SET revoked = NOW()
            WHERE id = $1 AND user_id = $2 AND revoked IS NULL
            "#,
            i64::from(id),
            i64::from(user_id),
        )
        .execute(&self.pool)
        .await
        .map_err(|e| AccessTokenCommandError::Persist(e.to_string()))?;

        if result.rows_affected() == 0 {
            return Err(AccessTokenCommandError::NotFound);
        }
        Ok(())
    }
}

#[async_trait]
impl AccessTokenQueryPort for PostgresAccessTokens {
    async fn get_access_token_by_hash(
        &self,
        hash: &TokenHash,
    ) -> Result<Option<AccessToken>, AccessTokenQueryError> {
        let row = sqlx::query_as!(
            AccessTokenRow,
            r#"
            SELECT id, user_id, name, permissions,
                created AS "created: Timestamp", revoked AS "revoked: Timestamp"
            FROM access_tokens
            WHERE token_hash = $1
            "#,
            hash.as_bytes(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AccessTokenQueryError::Infrastructure(e.to_string()))?;

        row.map(AccessToken::try_from).transpose()
    }

    async fn list_active_access_tokens(
        &self,
        user_id: UserId,
    ) -> Result<Vec<AccessToken>, AccessTokenQueryError> {
        let rows = sqlx::query_as!(
            AccessTokenRow,
            r#"
            SELECT id, user_id, name, permissions,
                created AS "created: Timestamp", revoked AS "revoked: Timestamp"
            FROM access_tokens
            WHERE user_id = $1 AND revoked IS NULL
            ORDER BY created DESC, id DESC
            "#,
            i64::from(user_id),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AccessTokenQueryError::Infrastructure(e.to_string()))?;

        rows.into_iter().map(AccessToken::try_from).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packrat_application::UserCommandPort;
    use packrat_domain::access_token::AccessTokenSecret;
    use packrat_domain::user::{Email, PasswordHash};

    use crate::postgres_user::PostgresUserCommand;

    async fn create_user(pool: &PgPool) -> UserId {
        create_user_with_email(pool, "token-user@example.com").await
    }

    async fn create_user_with_email(pool: &PgPool, email: &str) -> UserId {
        PostgresUserCommand::new(pool.clone())
            .create_user(Email::from(email), PasswordHash::generate("pw").unwrap())
            .await
            .unwrap()
            .id
    }

    fn new_token(user_id: UserId, access: TokenAccess) -> (NewAccessToken, String) {
        let (secret, token_hash) = AccessTokenSecret::generate();
        let token = NewAccessToken {
            user_id,
            name: AccessTokenName::parse("Laptop").unwrap(),
            token_hash,
            access,
        };
        (token, secret.into_string())
    }

    #[sqlx::test]
    async fn a_token_is_found_by_the_hash_of_its_secret(pool: PgPool) {
        let user_id = create_user(&pool).await;
        let tokens = PostgresAccessTokens::new(pool);

        for access in TokenAccess::ALL {
            let (new, secret) = new_token(user_id, access);
            let created = tokens.create_access_token(new).await.unwrap();

            let hash = AccessTokenSecret::hash_of(&secret).unwrap();
            let found = tokens.get_access_token_by_hash(&hash).await.unwrap();
            let found = found.unwrap();

            assert_eq!(found.id, created.id);
            assert_eq!(found.user_id, user_id);
            assert_eq!(found.name.as_str(), "Laptop");
            assert_eq!(found.access, access);
            assert_eq!(found.created, created.created);
            assert!(!found.is_revoked());
        }
    }

    #[sqlx::test]
    async fn an_unknown_hash_finds_nothing(pool: PgPool) {
        let (_, hash) = AccessTokenSecret::generate();

        let found = PostgresAccessTokens::new(pool)
            .get_access_token_by_hash(&hash)
            .await
            .unwrap();

        assert!(found.is_none());
    }

    #[sqlx::test]
    async fn a_revoked_token_is_found_as_revoked(pool: PgPool) {
        let user_id = create_user(&pool).await;
        let tokens = PostgresAccessTokens::new(pool);
        let (new, _) = new_token(user_id, TokenAccess::View);
        let hash = new.token_hash.clone();
        let id = tokens.create_access_token(new).await.unwrap().id;

        tokens.revoke_access_token(user_id, id).await.unwrap();

        let found = tokens.get_access_token_by_hash(&hash).await.unwrap();
        assert!(found.unwrap().is_revoked());
    }

    #[sqlx::test]
    async fn only_the_users_active_tokens_are_listed_newest_first(pool: PgPool) {
        let user_id = create_user(&pool).await;
        let other = create_user_with_email(&pool, "other@example.com").await;
        let tokens = PostgresAccessTokens::new(pool);
        let mut ids = Vec::new();
        for owner in [user_id, user_id, user_id, other] {
            let (new, _) = new_token(owner, TokenAccess::ViewAndEdit);
            ids.push(tokens.create_access_token(new).await.unwrap().id);
        }
        tokens.revoke_access_token(user_id, ids[1]).await.unwrap();

        let listed = tokens.list_active_access_tokens(user_id).await.unwrap();

        let listed: Vec<_> = listed.into_iter().map(|token| token.id).collect();
        assert_eq!(listed, [ids[2], ids[0]]);
    }

    #[sqlx::test]
    async fn only_the_users_active_tokens_can_be_revoked(pool: PgPool) {
        let user_id = create_user(&pool).await;
        let other = create_user_with_email(&pool, "other@example.com").await;
        let tokens = PostgresAccessTokens::new(pool);
        let (new, _) = new_token(user_id, TokenAccess::View);
        let id = tokens.create_access_token(new).await.unwrap().id;
        let not_found = Err(AccessTokenCommandError::NotFound);

        assert_eq!(tokens.revoke_access_token(other, id).await, not_found);
        assert_eq!(
            tokens
                .list_active_access_tokens(user_id)
                .await
                .unwrap()
                .len(),
            1
        );

        assert_eq!(tokens.revoke_access_token(user_id, id).await, Ok(()));
        assert_eq!(tokens.revoke_access_token(user_id, id).await, not_found);
    }

    #[sqlx::test]
    async fn permissions_are_stored_as_slugs_and_the_secret_is_not(pool: PgPool) {
        let user_id = create_user(&pool).await;
        let (new, secret) = new_token(user_id, TokenAccess::ViewAndEdit);
        PostgresAccessTokens::new(pool.clone())
            .create_access_token(new)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT permissions, access_tokens::TEXT AS "whole_row!" FROM access_tokens"#
        )
        .fetch_one(&pool)
        .await
        .unwrap();

        assert_eq!(row.permissions, ["assets.read", "assets.write"]);
        let secret_digits = secret.strip_prefix("packrat_").unwrap();
        assert!(!row.whole_row.contains(secret_digits));
    }
}
