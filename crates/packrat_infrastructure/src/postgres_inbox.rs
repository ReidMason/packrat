use async_trait::async_trait;
use packrat_application::{InboxCommandError, InboxQueryError, PhotoQueryError, PhotoQueryPort};
use packrat_domain::photo::{Photo, PhotoFormat, PhotoId};
use packrat_domain::tenant::TenantId;
use sqlx::{PgConnection, PgPool};

pub(crate) fn persist_error(err: sqlx::Error) -> InboxCommandError {
    InboxCommandError::Persist(err.to_string())
}

pub(crate) fn query_error(err: sqlx::Error) -> InboxQueryError {
    InboxQueryError::Infrastructure(err.to_string())
}

fn photo_query_error(err: impl std::fmt::Display) -> PhotoQueryError {
    PhotoQueryError::Infrastructure(err.to_string())
}

pub(crate) async fn insert_photo(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    photo: &Photo,
) -> Result<PhotoId, InboxCommandError> {
    sqlx::query_scalar!(
        "INSERT INTO photos (tenant_id, media_type, bytes) VALUES ($1, $2, $3) RETURNING id",
        i64::from(tenant_id),
        photo.format().media_type(),
        photo.bytes(),
    )
    .fetch_one(conn)
    .await
    .map(PhotoId::from)
    .map_err(persist_error)
}

// The photo must be locked, so nothing can start using it meanwhile.
pub(crate) async fn delete_unused_photo(
    conn: &mut PgConnection,
    id: PhotoId,
) -> Result<(), InboxCommandError> {
    sqlx::query!(
        "DELETE FROM photos p
         WHERE p.id = $1
           AND NOT EXISTS (SELECT 1 FROM drafts d WHERE d.photo_id = p.id)
           AND NOT EXISTS (SELECT 1 FROM group_photos g WHERE g.photo_id = p.id)
           AND NOT EXISTS (SELECT 1 FROM assets a WHERE a.photo_id = p.id)",
        i64::from(id),
    )
    .execute(conn)
    .await
    .map(|_| ())
    .map_err(persist_error)
}

/// Drafts, group photos, the photos they were started from, tag reviews, and the queue that
/// processes them.
pub struct PostgresInbox {
    pub(crate) pool: PgPool,
}

impl PostgresInbox {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PhotoQueryPort for PostgresInbox {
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
