use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use packrat_application::{
    DraftCommandError, DraftCommandPort, DraftQueryError, DraftQueryPort, DraftWithAuthor,
    PhotoQueryError, PhotoQueryPort,
};
use packrat_domain::draft::{Draft, DraftId};
use packrat_domain::photo::{Photo, PhotoFormat, PhotoId};
use packrat_domain::tenant::TenantId;
use packrat_domain::user::{Email, UserId};
use sqlx::PgPool;

use crate::timestamp::from_db;

fn persist_error(err: sqlx::Error) -> DraftCommandError {
    DraftCommandError::Persist(err.to_string())
}

fn draft_query_error(err: sqlx::Error) -> DraftQueryError {
    DraftQueryError::Infrastructure(err.to_string())
}

fn photo_query_error(err: impl std::fmt::Display) -> PhotoQueryError {
    PhotoQueryError::Infrastructure(err.to_string())
}

struct DraftRow {
    id: i64,
    tenant_id: i64,
    photo_id: i64,
    added_by: i64,
    created: Timestamp,
    author: String,
}

impl From<DraftRow> for DraftWithAuthor {
    fn from(row: DraftRow) -> Self {
        Self {
            draft: Draft {
                id: DraftId::from(row.id),
                tenant_id: TenantId::from(row.tenant_id),
                photo_id: PhotoId::from(row.photo_id),
                added_by: UserId::from(row.added_by),
                created: from_db(row.created),
            },
            author: Email::from(row.author),
        }
    }
}

/// Drafts and the photos they were started from.
pub struct PostgresDrafts {
    pool: PgPool,
}

impl PostgresDrafts {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl DraftCommandPort for PostgresDrafts {
    async fn add_draft(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
    ) -> Result<DraftWithAuthor, DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let photo_id = sqlx::query_scalar!(
            "INSERT INTO photos (tenant_id, media_type, bytes) VALUES ($1, $2, $3) RETURNING id",
            i64::from(tenant_id),
            photo.format().media_type(),
            photo.bytes(),
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(persist_error)?;
        let row = sqlx::query_as!(
            DraftRow,
            r#"WITH added AS (
                   INSERT INTO drafts (tenant_id, photo_id, added_by)
                   VALUES ($1, $2, $3)
                   RETURNING id, tenant_id, photo_id, added_by, created
               )
               SELECT a.id, a.tenant_id, a.photo_id, a.added_by,
                      a.created AS "created: Timestamp", u.email AS author
               FROM added a
               INNER JOIN users u ON u.id = a.added_by"#,
            i64::from(tenant_id),
            photo_id,
            i64::from(added_by),
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(persist_error)?;
        tx.commit().await.map_err(persist_error)?;
        Ok(row.into())
    }

    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        // Without the lock, discarding a shared photo's last drafts at once would orphan it.
        let photo_id = sqlx::query_scalar!(
            "SELECT p.id FROM photos p
             INNER JOIN drafts d ON d.photo_id = p.id
             WHERE d.tenant_id = $1 AND d.id = $2
             FOR UPDATE OF p",
            i64::from(tenant_id),
            i64::from(id),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(persist_error)?
        .ok_or(DraftCommandError::NotFound)?;
        let discarded = sqlx::query!("DELETE FROM drafts WHERE id = $1", i64::from(id))
            .execute(&mut *tx)
            .await
            .map_err(persist_error)?;
        if discarded.rows_affected() == 0 {
            return Err(DraftCommandError::NotFound);
        }
        sqlx::query!(
            "DELETE FROM photos p
             WHERE p.id = $1 AND NOT EXISTS (SELECT 1 FROM drafts d WHERE d.photo_id = p.id)",
            photo_id,
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl DraftQueryPort for PostgresDrafts {
    async fn list_drafts(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<DraftWithAuthor>, DraftQueryError> {
        let rows = sqlx::query_as!(
            DraftRow,
            r#"SELECT d.id, d.tenant_id, d.photo_id, d.added_by,
                      d.created AS "created: Timestamp", u.email AS author
               FROM drafts d
               INNER JOIN users u ON u.id = d.added_by
               WHERE d.tenant_id = $1
               ORDER BY d.id"#,
            i64::from(tenant_id),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(draft_query_error)?;
        Ok(rows.into_iter().map(DraftWithAuthor::from).collect())
    }

    async fn get_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<Option<DraftWithAuthor>, DraftQueryError> {
        let row = sqlx::query_as!(
            DraftRow,
            r#"SELECT d.id, d.tenant_id, d.photo_id, d.added_by,
                      d.created AS "created: Timestamp", u.email AS author
               FROM drafts d
               INNER JOIN users u ON u.id = d.added_by
               WHERE d.tenant_id = $1 AND d.id = $2"#,
            i64::from(tenant_id),
            i64::from(id),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(draft_query_error)?;
        Ok(row.map(DraftWithAuthor::from))
    }
}

#[async_trait]
impl PhotoQueryPort for PostgresDrafts {
    async fn get_photo(
        &self,
        tenant_id: TenantId,
        id: PhotoId,
    ) -> Result<Option<Photo>, PhotoQueryError> {
        let row = sqlx::query!(
            "SELECT media_type, bytes FROM photos WHERE tenant_id = $1 AND id = $2",
            i64::from(tenant_id),
            i64::from(id),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(photo_query_error)?;
        row.map(|row| {
            let format = PhotoFormat::from_media_type(&row.media_type).ok_or_else(|| {
                photo_query_error(format!("unknown media type {}", row.media_type))
            })?;
            Ok(Photo::from_stored(format, row.bytes))
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn insert_user(pool: &PgPool, email: &str) -> UserId {
        sqlx::query_scalar!(
            "INSERT INTO users (email, password_hash) VALUES ($1, 'x') RETURNING id",
            email,
        )
        .fetch_one(pool)
        .await
        .unwrap()
        .into()
    }

    async fn insert_tenant(pool: &PgPool) -> TenantId {
        sqlx::query_scalar!("INSERT INTO tenants (name) VALUES ('Home') RETURNING id")
            .fetch_one(pool)
            .await
            .unwrap()
            .into()
    }

    fn photo(subject: &str) -> Photo {
        Photo::parse([b"\xFF\xD8\xFF", subject.as_bytes()].concat()).unwrap()
    }

    #[sqlx::test]
    async fn an_added_draft_and_its_photo_can_be_read_only_in_its_tenant(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let elsewhere = insert_tenant(&pool).await;
        let drafts = PostgresDrafts::new(pool);

        let added = drafts.add_draft(home, ada, photo("spanner")).await.unwrap();

        assert_eq!(added.author.as_str(), "ada@example.com");
        let (id, photo_id) = (added.draft.id, added.draft.photo_id);
        assert_eq!(drafts.get_draft(home, id).await, Ok(Some(added)));
        assert_eq!(
            drafts.get_photo(home, photo_id).await,
            Ok(Some(photo("spanner")))
        );
        assert_eq!(drafts.get_draft(elsewhere, id).await, Ok(None));
        assert_eq!(drafts.get_photo(elsewhere, photo_id).await, Ok(None));
    }

    #[sqlx::test]
    async fn lists_the_drafts_of_one_tenant_oldest_first(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let grace = insert_user(&pool, "grace@example.com").await;
        let home = insert_tenant(&pool).await;
        let elsewhere = insert_tenant(&pool).await;
        let drafts = PostgresDrafts::new(pool);
        let first = drafts.add_draft(home, ada, photo("spanner")).await.unwrap();
        let second = drafts.add_draft(home, grace, photo("drill")).await.unwrap();
        drafts
            .add_draft(elsewhere, ada, photo("kettle"))
            .await
            .unwrap();

        assert_eq!(drafts.list_drafts(home).await, Ok(vec![first, second]));
    }

    #[sqlx::test]
    async fn discarding_deletes_the_draft_and_its_photo(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let elsewhere = insert_tenant(&pool).await;
        let drafts = PostgresDrafts::new(pool);
        let draft = drafts.add_draft(home, ada, photo("spanner")).await.unwrap();
        let (id, photo_id) = (draft.draft.id, draft.draft.photo_id);

        assert_eq!(
            drafts.discard_draft(elsewhere, id).await,
            Err(DraftCommandError::NotFound)
        );
        assert_eq!(drafts.discard_draft(home, id).await, Ok(()));

        assert_eq!(drafts.get_draft(home, id).await, Ok(None));
        assert_eq!(drafts.get_photo(home, photo_id).await, Ok(None));
        assert_eq!(
            drafts.discard_draft(home, id).await,
            Err(DraftCommandError::NotFound)
        );
    }

    async fn share_photo(pool: &PgPool, draft: &Draft) -> DraftId {
        sqlx::query_scalar!(
            "INSERT INTO drafts (tenant_id, photo_id, added_by) VALUES ($1, $2, $3) RETURNING id",
            i64::from(draft.tenant_id),
            i64::from(draft.photo_id),
            i64::from(draft.added_by),
        )
        .fetch_one(pool)
        .await
        .unwrap()
        .into()
    }

    #[sqlx::test]
    async fn a_shared_photo_lasts_until_its_last_draft_is_discarded(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let drafts = PostgresDrafts::new(pool.clone());
        let first = drafts.add_draft(home, ada, photo("shelf")).await.unwrap();
        let first = first.draft;
        let second = share_photo(&pool, &first).await;

        drafts.discard_draft(home, first.id).await.unwrap();
        assert_eq!(
            drafts.get_photo(home, first.photo_id).await,
            Ok(Some(photo("shelf")))
        );

        drafts.discard_draft(home, second).await.unwrap();
        assert_eq!(drafts.get_photo(home, first.photo_id).await, Ok(None));
    }

    #[sqlx::test]
    async fn discarding_every_draft_of_a_photo_at_once_still_deletes_it(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let drafts = PostgresDrafts::new(pool.clone());

        for _ in 0..20 {
            let first = drafts.add_draft(home, ada, photo("shelf")).await.unwrap();
            let first = first.draft;
            let second = share_photo(&pool, &first).await;

            let (a, b) = tokio::join!(
                drafts.discard_draft(home, first.id),
                drafts.discard_draft(home, second),
            );

            assert_eq!((a, b), (Ok(()), Ok(())));
            assert_eq!(drafts.get_photo(home, first.photo_id).await, Ok(None));
        }
    }
}
