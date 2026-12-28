use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use packrat_application::{
    DraftCommandError, DraftQueryError, GroupPhotoCommandPort, GroupPhotoQueryPort,
    GroupPhotoWithAuthor, QueueOutcome, SplitPhoto,
};
use packrat_domain::asset::AssetId;
use packrat_domain::draft::{DraftDetails, DraftState, ModelProblem};
use packrat_domain::group_photo::{GroupPhoto, GroupPhotoId, GroupPhotoState};
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tenant::TenantId;
use packrat_domain::user::{Email, UserId};
use sqlx::{PgConnection, PgExecutor};

use crate::postgres::lock_parent;
use crate::postgres_drafts::{
    PostgresDrafts, delete_unused_photo, draft_query_error, insert_draft, insert_photo,
    persist_error, release_claim,
};
use crate::timestamp::from_db;

struct GroupPhotoRow {
    id: i64,
    tenant_id: i64,
    photo_id: i64,
    added_by: i64,
    location_id: Option<i64>,
    created: Timestamp,
    state: String,
    attempts: i32,
    model_problem: Option<String>,
    author: String,
}

impl TryFrom<GroupPhotoRow> for GroupPhotoWithAuthor {
    type Error = String;

    fn try_from(row: GroupPhotoRow) -> Result<Self, String> {
        let state = GroupPhotoState::parse(&row.state)
            .ok_or_else(|| format!("unknown group photo state {}", row.state))?;
        let model_problem = row
            .model_problem
            .map(|p| ModelProblem::parse(&p).ok_or_else(|| format!("unknown model problem {p}")))
            .transpose()?;
        Ok(Self {
            group_photo: GroupPhoto {
                id: GroupPhotoId::from(row.id),
                tenant_id: TenantId::from(row.tenant_id),
                photo_id: PhotoId::from(row.photo_id),
                added_by: UserId::from(row.added_by),
                location: row.location_id.map(AssetId::from),
                created: from_db(row.created),
                state,
                attempts: row.attempts.unsigned_abs(),
                model_problem,
            },
            author: Email::from(row.author),
        })
    }
}

/// Finds a group photo in the given tenant, or in any if there is none.
async fn fetch_group_photo(
    executor: impl PgExecutor<'_>,
    tenant_id: Option<TenantId>,
    id: GroupPhotoId,
) -> Result<Option<GroupPhotoRow>, sqlx::Error> {
    sqlx::query_as!(
        GroupPhotoRow,
        r#"SELECT g.id, g.tenant_id, g.photo_id, g.added_by, g.location_id,
                  g.created AS "created: Timestamp", g.state, g.attempts, g.model_problem,
                  u.email AS author
           FROM group_photos g
           INNER JOIN users u ON u.id = g.added_by
           WHERE g.id = $1 AND ($2::BIGINT IS NULL OR g.tenant_id = $2)"#,
        i64::from(id),
        tenant_id.map(i64::from),
    )
    .fetch_optional(executor)
    .await
}

/// Finds a claimed group photo, whichever tenant it is in.
pub(crate) async fn find_group_photo(
    conn: &mut PgConnection,
    id: GroupPhotoId,
) -> Result<Option<GroupPhoto>, DraftCommandError> {
    let row = fetch_group_photo(conn, None, id)
        .await
        .map_err(persist_error)?;
    row.map(|row| GroupPhotoWithAuthor::try_from(row).map(|found| found.group_photo))
        .transpose()
        .map_err(DraftCommandError::Persist)
}

/// Marks a waiting group photo as processing and counts the attempt.
pub(crate) async fn start_group_photo(
    conn: &mut PgConnection,
    id: GroupPhotoId,
) -> Result<Option<GroupPhoto>, DraftCommandError> {
    sqlx::query!(
        "UPDATE group_photos SET state = 'processing', attempts = attempts + 1 WHERE id = $1",
        i64::from(id),
    )
    .execute(&mut *conn)
    .await
    .map_err(persist_error)?;
    find_group_photo(conn, id).await
}

/// Locks a group photo and its photo, in the order that `lock_photo` documents.
async fn lock_group_photo(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    id: GroupPhotoId,
) -> Result<PhotoId, DraftCommandError> {
    let photo_id = sqlx::query_scalar!(
        "SELECT p.id FROM photos p
         INNER JOIN group_photos g ON g.photo_id = p.id
         WHERE g.tenant_id = $1 AND g.id = $2
         FOR UPDATE OF p",
        i64::from(tenant_id),
        i64::from(id),
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(persist_error)?
    .ok_or(DraftCommandError::NotFound)?;
    sqlx::query!(
        "SELECT id FROM group_photos WHERE id = $1 FOR UPDATE",
        i64::from(id),
    )
    .fetch_optional(conn)
    .await
    .map_err(persist_error)?
    .ok_or(DraftCommandError::NotFound)?;
    Ok(photo_id.into())
}

async fn delete_group_photo(
    conn: &mut PgConnection,
    id: GroupPhotoId,
) -> Result<(), DraftCommandError> {
    sqlx::query!("DELETE FROM group_photos WHERE id = $1", i64::from(id))
        .execute(conn)
        .await
        .map(|_| ())
        .map_err(persist_error)
}

/// Puts drafts in the place of a locked group photo.
async fn replace_with_drafts(
    conn: &mut PgConnection,
    group_photo: &GroupPhoto,
    split: SplitPhoto,
) -> Result<(), DraftCommandError> {
    let (photos, state) = match split {
        SplitPhoto::Whole(state) => (vec![group_photo.photo_id], state),
        SplitPhoto::Things(things) => {
            let mut stored = Vec::with_capacity(things.len());
            for thing in &things {
                stored.push(insert_photo(conn, group_photo.tenant_id, thing).await?);
            }
            (stored, DraftState::Waiting)
        }
    };
    let details = DraftDetails::at_upload(group_photo.location);
    for photo in photos {
        insert_draft(
            conn,
            group_photo.tenant_id,
            group_photo.added_by,
            photo,
            &details,
            state,
        )
        .await?;
    }
    delete_group_photo(conn, group_photo.id).await?;
    delete_unused_photo(conn, group_photo.photo_id).await
}

impl PostgresDrafts {
    pub(crate) async fn finish_group_photo(
        &self,
        token: i64,
        group_photo: &GroupPhoto,
        outcome: QueueOutcome,
    ) -> Result<(), DraftCommandError> {
        if let QueueOutcome::DraftReady(_) = outcome {
            return Err(DraftCommandError::Persist(
                "a group photo can't be reviewed".into(),
            ));
        }
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let found = match lock_group_photo(&mut tx, group_photo.tenant_id, group_photo.id).await {
            Err(DraftCommandError::NotFound) => false,
            found => found.map(|_| true)?,
        };
        if !release_claim(&mut tx, token).await? {
            return Ok(());
        }
        if found {
            let state = outcome.group_photo_state();
            let not_counted = i32::from(!outcome.counts_as_attempt());
            let retry_after = outcome.retry_after().map(|delay| delay.as_secs_f64());
            let model_problem = outcome.model_problem(group_photo.model_problem);
            if let QueueOutcome::GroupPhotoSplit(split) = outcome {
                replace_with_drafts(&mut tx, group_photo, split).await?;
            } else {
                sqlx::query!(
                    "UPDATE group_photos
                     SET state = $1, attempts = attempts - $2,
                         next_attempt = COALESCE(NOW() + make_interval(secs => $3), next_attempt),
                         model_problem = $4
                     WHERE id = $5",
                    state.as_str(),
                    not_counted,
                    retry_after,
                    model_problem.map(ModelProblem::as_str),
                    i64::from(group_photo.id),
                )
                .execute(&mut *tx)
                .await
                .map_err(persist_error)?;
            }
        }
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl GroupPhotoCommandPort for PostgresDrafts {
    async fn add_group_photo(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        location: Option<AssetId>,
    ) -> Result<GroupPhotoWithAuthor, DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        if let Some(location) = location {
            lock_parent(&mut tx, i64::from(tenant_id), i64::from(location)).await?;
        }
        let photo_id = insert_photo(&mut tx, tenant_id, &photo).await?;
        let row = sqlx::query_as!(
            GroupPhotoRow,
            r#"WITH added AS (
                   INSERT INTO group_photos (tenant_id, photo_id, added_by, location_id)
                   VALUES ($1, $2, $3, $4)
                   RETURNING *
               )
               SELECT a.id, a.tenant_id, a.photo_id, a.added_by, a.location_id,
                      a.created AS "created: Timestamp", a.state, a.attempts, a.model_problem,
                      u.email AS author
               FROM added a
               INNER JOIN users u ON u.id = a.added_by"#,
            i64::from(tenant_id),
            i64::from(photo_id),
            i64::from(added_by),
            location.map(i64::from),
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(persist_error)?;
        tx.commit().await.map_err(persist_error)?;
        row.try_into().map_err(DraftCommandError::Persist)
    }

    async fn retry_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<(), DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        lock_group_photo(&mut tx, tenant_id, id).await?;
        sqlx::query!(
            "UPDATE group_photos SET state = 'waiting', attempts = 0, next_attempt = NOW(),
                                     model_problem = NULL
             WHERE id = $1 AND state = 'failed'",
            i64::from(id),
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;
        tx.commit().await.map_err(persist_error)
    }

    async fn discard_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<(), DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let photo_id = lock_group_photo(&mut tx, tenant_id, id).await?;
        delete_group_photo(&mut tx, id).await?;
        delete_unused_photo(&mut tx, photo_id).await?;
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl GroupPhotoQueryPort for PostgresDrafts {
    async fn list_group_photos(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<GroupPhotoWithAuthor>, DraftQueryError> {
        let rows = sqlx::query_as!(
            GroupPhotoRow,
            r#"SELECT g.id, g.tenant_id, g.photo_id, g.added_by, g.location_id,
                      g.created AS "created: Timestamp", g.state, g.attempts, g.model_problem,
                      u.email AS author
               FROM group_photos g
               INNER JOIN users u ON u.id = g.added_by
               WHERE g.tenant_id = $1
               ORDER BY g.id"#,
            i64::from(tenant_id),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(draft_query_error)?;
        rows.into_iter()
            .map(|row| row.try_into().map_err(DraftQueryError::Infrastructure))
            .collect()
    }

    async fn get_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<Option<GroupPhotoWithAuthor>, DraftQueryError> {
        let row = fetch_group_photo(&self.pool, Some(tenant_id), id)
            .await
            .map_err(draft_query_error)?;
        row.map(|row| row.try_into().map_err(DraftQueryError::Infrastructure))
            .transpose()
    }
}
