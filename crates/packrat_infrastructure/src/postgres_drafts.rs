use std::time::Duration;

use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use packrat_application::{
    AssetWithTags, DraftApproval, DraftCommandError, DraftCommandPort, DraftQueryError,
    DraftQueryPort, DraftWithAuthor, EntryKind, PhotoQueryError, PhotoQueryPort, QueueClaim,
    QueueEntry, QueueOutcome, QueuePort,
};
use packrat_domain::asset::{AssetDescription, AssetId, AssetName};
use packrat_domain::draft::{
    Draft, DraftDetails, DraftEdits, DraftField, DraftId, DraftRevision, DraftState, ModelProblem,
};
use packrat_domain::photo::{Photo, PhotoFormat, PhotoId};
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::{Email, UserId};
use sqlx::{PgConnection, PgExecutor, PgPool};

use crate::postgres::{insert_asset, lock_parent};
use crate::postgres_group_photos::{find_group_photo, start_group_photo};
use crate::timestamp::from_db;

pub(crate) fn persist_error(err: sqlx::Error) -> DraftCommandError {
    DraftCommandError::Persist(err.to_string())
}

pub(crate) fn draft_query_error(err: sqlx::Error) -> DraftQueryError {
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
    state: String,
    attempts: i32,
    model_problem: Option<String>,
    revision: i64,
    name: Option<String>,
    description: Option<String>,
    tags: Vec<String>,
    is_container: bool,
    location_id: Option<i64>,
    edited_fields: Vec<String>,
    author: String,
}

impl TryFrom<DraftRow> for DraftWithAuthor {
    type Error = String;

    fn try_from(row: DraftRow) -> Result<Self, String> {
        let edited = row
            .edited_fields
            .iter()
            .map(|name| DraftField::parse(name).ok_or_else(|| format!("unknown field {name}")))
            .collect::<Result<_, _>>()?;
        let state = DraftState::parse(&row.state)
            .ok_or_else(|| format!("unknown draft state {}", row.state))?;
        let model_problem = row
            .model_problem
            .map(|p| ModelProblem::parse(&p).ok_or_else(|| format!("unknown model problem {p}")))
            .transpose()?;
        Ok(Self {
            draft: Draft {
                id: DraftId::from(row.id),
                tenant_id: TenantId::from(row.tenant_id),
                photo_id: PhotoId::from(row.photo_id),
                added_by: UserId::from(row.added_by),
                created: from_db(row.created),
                state,
                attempts: row.attempts.unsigned_abs(),
                model_problem,
                revision: DraftRevision::from(row.revision),
                details: DraftDetails {
                    name: row.name.map(AssetName::from),
                    description: row.description.map(AssetDescription::from),
                    tags: row.tags.into_iter().map(TagName::from).collect(),
                    is_container: row.is_container,
                    location: row.location_id.map(AssetId::from),
                    edited,
                },
            },
            author: Email::from(row.author),
        })
    }
}

fn tag_names(details: &DraftDetails) -> Vec<String> {
    details.tags.iter().cloned().map(String::from).collect()
}

fn edited_names(details: &DraftDetails) -> Vec<String> {
    details.edited.iter().map(|f| f.as_str().into()).collect()
}

async fn fetch_draft(
    executor: impl PgExecutor<'_>,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<Option<DraftRow>, sqlx::Error> {
    sqlx::query_as!(
        DraftRow,
        r#"SELECT d.id, d.tenant_id, d.photo_id, d.added_by,
                  d.created AS "created: Timestamp", d.state, d.attempts,
                  d.model_problem, d.revision, d.name, d.description, d.tags,
                  d.is_container, d.location_id, d.edited_fields, u.email AS author
           FROM drafts d
           INNER JOIN users u ON u.id = d.added_by
           WHERE d.tenant_id = $1 AND d.id = $2"#,
        i64::from(tenant_id),
        i64::from(id),
    )
    .fetch_optional(executor)
    .await
}

/// Locks a draft's photo, so nothing else can start or stop using it until the transaction ends.
///
/// Lock order: photo, drafts, group photos, claim, location, tags. Skip any you don't need, but never go back.
async fn lock_photo(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<PhotoId, DraftCommandError> {
    sqlx::query_scalar!(
        "SELECT p.id FROM photos p
         INNER JOIN drafts d ON d.photo_id = p.id
         WHERE d.tenant_id = $1 AND d.id = $2
         FOR UPDATE OF p",
        i64::from(tenant_id),
        i64::from(id),
    )
    .fetch_optional(conn)
    .await
    .map_err(persist_error)?
    .map(PhotoId::from)
    .ok_or(DraftCommandError::NotFound)
}

/// Locks a draft and returns it as it was once the lock was held.
async fn lock_draft(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<Draft, DraftCommandError> {
    sqlx::query!(
        "SELECT id FROM drafts WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
        i64::from(tenant_id),
        i64::from(id),
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(persist_error)?
    .ok_or(DraftCommandError::NotFound)?;
    let row = fetch_draft(conn, tenant_id, id)
        .await
        .map_err(persist_error)?
        .ok_or(DraftCommandError::NotFound)?;
    let found = DraftWithAuthor::try_from(row).map_err(DraftCommandError::Persist)?;
    Ok(found.draft)
}

async fn store_details(
    conn: &mut PgConnection,
    id: DraftId,
    details: &DraftDetails,
) -> Result<DraftRevision, DraftCommandError> {
    sqlx::query_scalar!(
        "UPDATE drafts
         SET name = $1, description = $2, tags = $3, is_container = $4, location_id = $5,
             edited_fields = $6, revision = revision + 1
         WHERE id = $7
         RETURNING revision",
        details.name.as_ref().map(|name| name.as_str()),
        details.description.as_ref().map(AssetDescription::as_str),
        &tag_names(details),
        details.is_container,
        details.location.map(i64::from),
        &edited_names(details),
        i64::from(id),
    )
    .fetch_one(conn)
    .await
    .map(DraftRevision::from)
    .map_err(persist_error)
}

/// Deletes the draft, or fails if someone else already did.
async fn delete_draft(conn: &mut PgConnection, id: DraftId) -> Result<(), DraftCommandError> {
    let deleted = sqlx::query!("DELETE FROM drafts WHERE id = $1", i64::from(id))
        .execute(conn)
        .await
        .map_err(persist_error)?;
    if deleted.rows_affected() == 0 {
        return Err(DraftCommandError::NotFound);
    }
    Ok(())
}

/// Stores a draft for a photo that is already stored.
pub(crate) async fn insert_draft(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    added_by: UserId,
    photo_id: PhotoId,
    details: &DraftDetails,
    state: DraftState,
) -> Result<DraftWithAuthor, DraftCommandError> {
    let row = sqlx::query_as!(
        DraftRow,
        r#"WITH added AS (
               INSERT INTO drafts (tenant_id, photo_id, added_by, name, description, tags,
                                   is_container, location_id, edited_fields, state)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
               RETURNING *
           )
           SELECT a.id, a.tenant_id, a.photo_id, a.added_by,
                  a.created AS "created: Timestamp", a.state, a.attempts,
                  a.model_problem, a.revision, a.name, a.description, a.tags,
                  a.is_container, a.location_id, a.edited_fields, u.email AS author
           FROM added a
           INNER JOIN users u ON u.id = a.added_by"#,
        i64::from(tenant_id),
        i64::from(photo_id),
        i64::from(added_by),
        details.name.as_ref().map(|name| name.as_str()),
        details.description.as_ref().map(AssetDescription::as_str),
        &tag_names(details),
        details.is_container,
        details.location.map(i64::from),
        &edited_names(details),
        state.as_str(),
    )
    .fetch_one(conn)
    .await
    .map_err(persist_error)?;
    row.try_into().map_err(DraftCommandError::Persist)
}

pub(crate) async fn insert_photo(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    photo: &Photo,
) -> Result<PhotoId, DraftCommandError> {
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

/// Deletes a locked photo once nothing uses it.
pub(crate) async fn delete_unused_photo(
    conn: &mut PgConnection,
    id: PhotoId,
) -> Result<(), DraftCommandError> {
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

/// Marks a waiting draft as processing and counts the attempt.
async fn start_draft(
    conn: &mut PgConnection,
    id: DraftId,
) -> Result<Option<Draft>, DraftCommandError> {
    sqlx::query!(
        "UPDATE drafts SET state = 'processing', attempts = attempts + 1 WHERE id = $1",
        i64::from(id),
    )
    .execute(&mut *conn)
    .await
    .map_err(persist_error)?;
    find_draft(conn, id).await
}

/// Finds a claimed draft, whichever tenant it is in.
async fn find_draft(
    conn: &mut PgConnection,
    id: DraftId,
) -> Result<Option<Draft>, DraftCommandError> {
    let tenant_id =
        sqlx::query_scalar!("SELECT tenant_id FROM drafts WHERE id = $1", i64::from(id))
            .fetch_optional(&mut *conn)
            .await
            .map_err(persist_error)?;
    let Some(tenant_id) = tenant_id else {
        return Ok(None);
    };
    let row = fetch_draft(conn, tenant_id.into(), id)
        .await
        .map_err(persist_error)?;
    row.map(|row| DraftWithAuthor::try_from(row).map(|found| found.draft))
        .transpose()
        .map_err(DraftCommandError::Persist)
}

fn parse_kind(kind: &str) -> Result<EntryKind, DraftCommandError> {
    EntryKind::parse(kind)
        .ok_or_else(|| DraftCommandError::Persist(format!("unknown queue entry kind {kind}")))
}

/// Takes the single claim and returns its token, or `None` if another server holds it.
async fn hold_claim(
    conn: &mut PgConnection,
    kind: EntryKind,
    entry_id: i64,
) -> Result<Option<i64>, DraftCommandError> {
    sqlx::query_scalar!(
        "INSERT INTO queue_claim (kind, entry_id) VALUES ($1, $2)
         ON CONFLICT DO NOTHING RETURNING token",
        kind.as_str(),
        entry_id,
    )
    .fetch_optional(conn)
    .await
    .map_err(persist_error)
}

/// Lets the next entry be claimed. Returns false if the claim was already lost.
pub(crate) async fn release_claim(
    conn: &mut PgConnection,
    token: i64,
) -> Result<bool, DraftCommandError> {
    let released = sqlx::query!("DELETE FROM queue_claim WHERE token = $1", token)
        .execute(conn)
        .await
        .map_err(persist_error)?;
    Ok(released.rows_affected() > 0)
}

/// Drafts, group photos, the photos they were started from, and the queue that processes them.
pub struct PostgresDrafts {
    pub(crate) pool: PgPool,
}

impl PostgresDrafts {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn finish_draft(
        &self,
        token: i64,
        draft: &Draft,
        outcome: QueueOutcome,
    ) -> Result<(), DraftCommandError> {
        if let QueueOutcome::GroupPhotoSplit(_) = outcome {
            return Err(DraftCommandError::Persist("a draft can't be split".into()));
        }
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let found = match lock_draft(&mut tx, draft.tenant_id, draft.id).await {
            Err(DraftCommandError::NotFound) => None,
            found => Some(found?),
        };
        if !release_claim(&mut tx, token).await? {
            return Ok(());
        }
        if let Some(Draft { mut details, .. }) = found {
            sqlx::query!(
                "UPDATE drafts
                 SET state = $1, attempts = attempts - $2,
                     next_attempt = COALESCE(NOW() + make_interval(secs => $3), next_attempt),
                     model_problem = $4
                 WHERE id = $5",
                outcome.draft_state().as_str(),
                i32::from(!outcome.counts_as_attempt()),
                outcome.retry_after().map(|delay| delay.as_secs_f64()),
                outcome
                    .model_problem(draft.model_problem)
                    .map(ModelProblem::as_str),
                i64::from(draft.id),
            )
            .execute(&mut *tx)
            .await
            .map_err(persist_error)?;
            if let QueueOutcome::DraftReady(Some(suggested)) = outcome {
                let before = details.clone();
                details.fill_unedited(suggested.into());
                if details != before {
                    store_details(&mut tx, draft.id, &details).await?;
                }
            }
        }
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl DraftCommandPort for PostgresDrafts {
    async fn add_draft(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        details: DraftDetails,
        state: DraftState,
    ) -> Result<DraftWithAuthor, DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        if let Some(location) = details.location {
            lock_parent(&mut tx, i64::from(tenant_id), i64::from(location)).await?;
        }
        let photo_id = insert_photo(&mut tx, tenant_id, &photo).await?;
        let added = insert_draft(&mut tx, tenant_id, added_by, photo_id, &details, state).await?;
        tx.commit().await.map_err(persist_error)?;
        Ok(added)
    }

    async fn edit_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        edits: DraftEdits,
    ) -> Result<DraftRevision, DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let mut details = lock_draft(&mut tx, tenant_id, id).await?.details;
        if let Some(Some(location)) = edits.location {
            lock_parent(&mut tx, i64::from(tenant_id), i64::from(location)).await?;
        }
        details.edit(edits);
        let revision = store_details(&mut tx, id, &details).await?;
        tx.commit().await.map_err(persist_error)?;
        Ok(revision)
    }

    async fn approve_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        approval: DraftApproval,
    ) -> Result<AssetWithTags, DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let photo_id = lock_photo(&mut tx, tenant_id, id).await?;
        let Draft {
            mut details,
            revision,
            ..
        } = lock_draft(&mut tx, tenant_id, id).await?;
        if approval.revision.is_some_and(|seen| seen != revision) {
            return Err(DraftCommandError::ChangedMeanwhile);
        }
        if let Some(location) = approval.location {
            details.location = location;
        }
        let new_asset = details
            .into_new_asset()
            .ok_or(DraftCommandError::NameMissing)?;
        let approved = insert_asset(&mut tx, tenant_id, new_asset, Some(photo_id)).await?;
        delete_draft(&mut tx, id).await?;
        tx.commit().await.map_err(persist_error)?;
        Ok(approved)
    }

    async fn retry_draft(&self, tenant_id: TenantId, id: DraftId) -> Result<(), DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        lock_draft(&mut tx, tenant_id, id).await?;
        sqlx::query!(
            "UPDATE drafts SET state = 'waiting', attempts = 0, next_attempt = NOW(),
                               model_problem = NULL
             WHERE id = $1 AND state = 'failed'",
            i64::from(id),
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;
        tx.commit().await.map_err(persist_error)
    }

    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        // Without the lock, discarding a shared photo's last drafts at once would orphan it.
        let photo_id = lock_photo(&mut tx, tenant_id, id).await?;
        delete_draft(&mut tx, id).await?;
        delete_unused_photo(&mut tx, photo_id).await?;
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl QueuePort for PostgresDrafts {
    async fn claim_next(&self) -> Result<Option<QueueClaim>, DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let next = sqlx::query!(
            r#"WITH draft AS (
                   SELECT id, next_attempt FROM drafts
                   WHERE state = 'waiting' AND next_attempt <= NOW()
                     AND NOT EXISTS (SELECT 1 FROM queue_claim)
                   ORDER BY next_attempt, id
                   LIMIT 1
                   FOR UPDATE SKIP LOCKED
               ), group_photo AS (
                   SELECT id, next_attempt FROM group_photos
                   WHERE state = 'waiting' AND next_attempt <= NOW()
                     AND NOT EXISTS (SELECT 1 FROM queue_claim)
                   ORDER BY next_attempt, id
                   LIMIT 1
                   FOR UPDATE SKIP LOCKED
               )
               SELECT kind AS "kind!", id AS "id!" FROM (
                   SELECT 'draft' AS kind, id, next_attempt FROM draft
                   UNION ALL
                   SELECT 'group_photo', id, next_attempt FROM group_photo
               ) due
               ORDER BY next_attempt, kind
               LIMIT 1"#
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(persist_error)?;
        let Some(next) = next else {
            return Ok(None);
        };
        let kind = parse_kind(&next.kind)?;
        // Another server may have claimed an entry since the check above. The insert waits for it.
        let Some(token) = hold_claim(&mut tx, kind, next.id).await? else {
            return Ok(None);
        };
        let entry = match kind {
            EntryKind::Draft => start_draft(&mut tx, next.id.into())
                .await?
                .map(QueueEntry::Draft),
            EntryKind::GroupPhoto => start_group_photo(&mut tx, next.id.into())
                .await?
                .map(QueueEntry::GroupPhoto),
        }
        .ok_or(DraftCommandError::NotFound)?;
        tx.commit().await.map_err(persist_error)?;
        Ok(Some(QueueClaim { entry, token }))
    }

    async fn renew_claim(&self, claim: &QueueClaim) -> Result<bool, DraftCommandError> {
        let renewed = sqlx::query!(
            "UPDATE queue_claim SET renewed = NOW() WHERE token = $1",
            claim.token,
        )
        .execute(&self.pool)
        .await
        .map_err(persist_error)?;
        Ok(renewed.rows_affected() > 0)
    }

    async fn take_over_claim(
        &self,
        silence: Duration,
    ) -> Result<Option<QueueClaim>, DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let taken = sqlx::query!(
            "UPDATE queue_claim SET token = DEFAULT, renewed = NOW()
             WHERE renewed <= NOW() - make_interval(secs => $1)
             RETURNING kind, entry_id, token",
            silence.as_secs_f64(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(persist_error)?;
        let Some(taken) = taken else {
            return Ok(None);
        };
        let entry = match parse_kind(&taken.kind)? {
            EntryKind::Draft => find_draft(&mut tx, taken.entry_id.into())
                .await?
                .map(QueueEntry::Draft),
            EntryKind::GroupPhoto => find_group_photo(&mut tx, taken.entry_id.into())
                .await?
                .map(QueueEntry::GroupPhoto),
        };
        if entry.is_none() {
            release_claim(&mut tx, taken.token).await?;
        }
        tx.commit().await.map_err(persist_error)?;
        Ok(entry.map(|entry| QueueClaim {
            entry,
            token: taken.token,
        }))
    }

    async fn finish(
        &self,
        claim: &QueueClaim,
        outcome: QueueOutcome,
    ) -> Result<(), DraftCommandError> {
        match &claim.entry {
            QueueEntry::Draft(draft) => self.finish_draft(claim.token, draft, outcome).await,
            QueueEntry::GroupPhoto(photo) => {
                self.finish_group_photo(claim.token, photo, outcome).await
            }
        }
    }

    async fn retry_failed(&self, tenant_id: TenantId) -> Result<(), DraftCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        // Locking in order keeps two of these from deadlocking.
        sqlx::query!(
            "UPDATE drafts SET state = 'waiting', attempts = 0, next_attempt = NOW(),
                               model_problem = NULL
             WHERE id IN (
                 SELECT id FROM drafts
                 WHERE tenant_id = $1 AND state = 'failed'
                 ORDER BY id
                 FOR UPDATE
             )",
            i64::from(tenant_id),
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;
        sqlx::query!(
            "UPDATE group_photos SET state = 'waiting', attempts = 0, next_attempt = NOW(),
                                     model_problem = NULL
             WHERE id IN (
                 SELECT id FROM group_photos
                 WHERE tenant_id = $1 AND state = 'failed'
                 ORDER BY id
                 FOR UPDATE
             )",
            i64::from(tenant_id),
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
                      d.created AS "created: Timestamp", d.state, d.attempts,
                  d.model_problem, d.revision, d.name, d.description, d.tags,
                      d.is_container, d.location_id, d.edited_fields, u.email AS author
               FROM drafts d
               INNER JOIN users u ON u.id = d.added_by
               WHERE d.tenant_id = $1
               ORDER BY d.id"#,
            i64::from(tenant_id),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(draft_query_error)?;
        rows.into_iter()
            .map(|row| row.try_into().map_err(DraftQueryError::Infrastructure))
            .collect()
    }

    async fn get_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<Option<DraftWithAuthor>, DraftQueryError> {
        let row = fetch_draft(&self.pool, tenant_id, id)
            .await
            .map_err(draft_query_error)?;
        row.map(|row| row.try_into().map_err(DraftQueryError::Infrastructure))
            .transpose()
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
    use std::collections::BTreeSet;

    use super::*;
    use crate::postgres::{PostgresAssetCommand, PostgresAssetQuery, run_migrations};
    use crate::postgres_tags::PostgresTags;
    use packrat_application::{
        AssetCommandError, AssetCommandPort, AssetQueryPort, FailedAttempt, SuggestedDetails,
        TagCommandPort, TagQueryPort,
    };
    use packrat_application::{GroupPhotoCommandPort, GroupPhotoQueryPort, SplitPhoto};
    use packrat_domain::group_photo::{GroupPhoto, GroupPhotoId, GroupPhotoState};
    use packrat_domain::partial_asset::PartialAsset;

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

    async fn insert_asset(pool: &PgPool, tenant_id: TenantId, is_container: bool) -> AssetId {
        sqlx::query_scalar!(
            "INSERT INTO assets (name, tenant_id, is_container) VALUES ('Drawer', $1, $2)
             RETURNING id",
            i64::from(tenant_id),
            is_container,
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

        let added = drafts
            .add_draft(
                home,
                ada,
                photo("spanner"),
                DraftDetails::default(),
                DraftState::Ready,
            )
            .await
            .unwrap();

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
    async fn a_chosen_location_is_kept_with_the_draft(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let drawer = insert_asset(&pool, home, true).await;
        let drafts = PostgresDrafts::new(pool);
        let details = DraftDetails::at_upload(Some(drawer));

        let added = drafts
            .add_draft(
                home,
                ada,
                photo("spanner"),
                details.clone(),
                DraftState::Ready,
            )
            .await
            .unwrap();

        assert_eq!(added.draft.details, details);
        assert_eq!(
            drafts.get_draft(home, added.draft.id).await,
            Ok(Some(added.clone()))
        );
        assert_eq!(drafts.list_drafts(home).await, Ok(vec![added]));
    }

    #[sqlx::test]
    async fn an_unusable_location_leaves_no_draft_or_photo(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let elsewhere = insert_tenant(&pool).await;
        let spanner = insert_asset(&pool, home, false).await;
        let foreign = insert_asset(&pool, elsewhere, true).await;
        let deleted = insert_asset(&pool, home, true).await;
        sqlx::query!(
            "UPDATE assets SET deleted = NOW() WHERE id = $1",
            i64::from(deleted)
        )
        .execute(&pool)
        .await
        .unwrap();
        let drafts = PostgresDrafts::new(pool.clone());

        for (location, error) in [
            (spanner, DraftCommandError::LocationNotAContainer),
            (foreign, DraftCommandError::LocationNotFound),
            (deleted, DraftCommandError::LocationNotFound),
            (AssetId::from(999), DraftCommandError::LocationNotFound),
        ] {
            let details = DraftDetails::at_upload(Some(location));
            assert_eq!(
                drafts
                    .add_draft(home, ada, photo("drill"), details, DraftState::Ready)
                    .await,
                Err(error)
            );
        }

        assert_eq!(drafts.list_drafts(home).await, Ok(vec![]));
        let photos = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!" FROM photos"#)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(photos, 0);
    }

    #[sqlx::test]
    async fn lists_the_drafts_of_one_tenant_oldest_first(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let grace = insert_user(&pool, "grace@example.com").await;
        let home = insert_tenant(&pool).await;
        let elsewhere = insert_tenant(&pool).await;
        let drafts = PostgresDrafts::new(pool);
        let first = drafts
            .add_draft(
                home,
                ada,
                photo("spanner"),
                DraftDetails::default(),
                DraftState::Ready,
            )
            .await
            .unwrap();
        let second = drafts
            .add_draft(
                home,
                grace,
                photo("drill"),
                DraftDetails::default(),
                DraftState::Ready,
            )
            .await
            .unwrap();
        drafts
            .add_draft(
                elsewhere,
                ada,
                photo("kettle"),
                DraftDetails::default(),
                DraftState::Ready,
            )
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
        let draft = drafts
            .add_draft(
                home,
                ada,
                photo("spanner"),
                DraftDetails::default(),
                DraftState::Ready,
            )
            .await
            .unwrap();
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
        let first = drafts
            .add_draft(
                home,
                ada,
                photo("shelf"),
                DraftDetails::default(),
                DraftState::Ready,
            )
            .await
            .unwrap();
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
            let first = drafts
                .add_draft(
                    home,
                    ada,
                    photo("shelf"),
                    DraftDetails::default(),
                    DraftState::Ready,
                )
                .await
                .unwrap();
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

    struct Home {
        pool: PgPool,
        drafts: PostgresDrafts,
        assets: PostgresAssetCommand,
        ada: UserId,
        id: TenantId,
    }

    impl Home {
        async fn new(pool: PgPool) -> Self {
            Self {
                ada: insert_user(&pool, "ada@example.com").await,
                id: insert_tenant(&pool).await,
                drafts: PostgresDrafts::new(pool.clone()),
                assets: PostgresAssetCommand::new(pool.clone()),
                pool,
            }
        }

        async fn draft(&self, edits: DraftEdits) -> Draft {
            self.draft_in(DraftState::Ready, edits).await
        }

        async fn waiting(&self) -> Draft {
            self.draft_in(DraftState::Waiting, DraftEdits::default())
                .await
        }

        async fn group_photo(&self) -> GroupPhoto {
            self.drafts
                .add_group_photo(self.id, self.ada, photo("shelf"), None)
                .await
                .unwrap()
                .group_photo
        }

        async fn group_photo_state(&self, id: GroupPhotoId) -> Option<GroupPhotoState> {
            let found = self.drafts.get_group_photo(self.id, id).await.unwrap();
            found.map(|found| found.group_photo.state)
        }

        async fn claim(&self) -> Option<QueueClaim> {
            self.drafts.claim_next().await.unwrap()
        }

        async fn finish(&self, claim: &QueueClaim, outcome: QueueOutcome) {
            let finished = self.drafts.finish(claim, outcome).await;
            assert_eq!(finished, Ok(()));
        }

        /// Moves everything stored about the queue into the past, instead of waiting.
        async fn time_passes(&self, time: Duration) {
            for table in [
                "drafts SET next_attempt = next_attempt",
                "group_photos SET next_attempt = next_attempt",
                "queue_claim SET renewed = renewed",
            ] {
                sqlx::query(&format!("UPDATE {table} - make_interval(secs => $1)"))
                    .bind(time.as_secs_f64())
                    .execute(&self.pool)
                    .await
                    .unwrap();
            }
        }

        async fn state(&self, id: DraftId) -> Option<DraftState> {
            let found = self.drafts.get_draft(self.id, id).await.unwrap();
            found.map(|found| found.draft.state)
        }

        async fn draft_in(&self, state: DraftState, edits: DraftEdits) -> Draft {
            let mut details = DraftDetails::default();
            details.edit(edits);
            self.drafts
                .add_draft(self.id, self.ada, photo("spanner"), details, state)
                .await
                .unwrap()
                .draft
        }

        async fn details(&self, id: DraftId) -> Option<DraftDetails> {
            let found = self.drafts.get_draft(self.id, id).await.unwrap();
            found.map(|found| found.draft.details)
        }

        async fn asset_names(&self) -> Vec<String> {
            let query = PostgresAssetQuery::new(self.pool.clone());
            let listed = query.list_active_assets(self.id).await.unwrap();
            listed.into_iter().map(|a| a.asset.name.into()).collect()
        }

        async fn photo_exists(&self, id: PhotoId) -> bool {
            let found = self.drafts.get_photo(self.id, id).await.unwrap();
            found.is_some()
        }
    }

    fn named(name: &str) -> DraftEdits {
        DraftEdits {
            name: Some(AssetName::parse(name)),
            ..Default::default()
        }
    }

    fn tagged(names: &[&str]) -> DraftEdits {
        DraftEdits {
            tags: Some(names.iter().copied().map(TagName::from).collect()),
            ..Default::default()
        }
    }

    fn in_container(name: &str, location: AssetId) -> DraftEdits {
        DraftEdits {
            location: Some(Some(location)),
            ..named(name)
        }
    }

    fn improve(location: AssetId) -> PartialAsset {
        PartialAsset {
            parent: Some(Some(location)),
            add_tags: vec![TagName::from("Tool"), TagName::from("Metal")],
            ..Default::default()
        }
    }

    fn unmark() -> PartialAsset {
        PartialAsset {
            is_container: Some(false),
            ..Default::default()
        }
    }

    #[sqlx::test]
    async fn edits_are_stored_with_the_fields_they_changed(pool: PgPool) {
        let home = Home::new(pool).await;
        let drawer = insert_asset(&home.pool, home.id, true).await;
        let draft = home.draft(DraftEdits::default()).await;
        let mut expected = DraftDetails::default();
        let mut revision = draft.revision;

        for edits in [
            DraftEdits {
                description: Some(AssetDescription::parse("Red")),
                tags: Some(vec![TagName::from("Tool")]),
                is_container: Some(true),
                ..in_container("Toolbox", drawer)
            },
            DraftEdits {
                name: Some(None),
                location: Some(None),
                ..Default::default()
            },
            DraftEdits::default(),
        ] {
            expected.edit(edits.clone());
            let edited = home.drafts.edit_draft(home.id, draft.id, edits).await;
            revision = revision.next();
            assert_eq!(edited, Ok(revision));
            assert_eq!(home.details(draft.id).await, Some(expected.clone()));
        }

        let elsewhere = insert_tenant(&home.pool).await;
        let foreign = home.drafts.edit_draft(elsewhere, draft.id, named("Mine"));
        assert_eq!(foreign.await, Err(DraftCommandError::NotFound));
    }

    #[sqlx::test]
    async fn simultaneous_edits_to_different_fields_are_all_kept(pool: PgPool) {
        let home = Home::new(pool).await;

        for _ in 0..20 {
            let draft = home.draft(DraftEdits::default()).await;
            let edit = |edits| home.drafts.edit_draft(home.id, draft.id, edits);
            let (a, b) = tokio::join!(edit(named("Spanner")), edit(tagged(&["Tool"])));
            assert!(a.is_ok() && b.is_ok() && a != b);

            let mut expected = DraftDetails::default();
            expected.edit(named("Spanner"));
            expected.edit(tagged(&["Tool"]));
            assert_eq!(home.details(draft.id).await, Some(expected));
        }
    }

    #[sqlx::test]
    async fn approving_moves_the_photo_from_the_draft_to_the_asset(pool: PgPool) {
        let home = Home::new(pool).await;
        let drawer = insert_asset(&home.pool, home.id, true).await;
        let draft = home
            .draft(DraftEdits {
                tags: Some(vec![TagName::from("Tool")]),
                ..in_container("Spanner", drawer)
            })
            .await;

        let approved = home
            .drafts
            .approve_draft(home.id, draft.id, DraftApproval::default())
            .await
            .unwrap();

        assert_eq!(approved.asset.parent, Some(drawer));
        assert_eq!(approved.asset.photo, Some(draft.photo_id));
        assert_eq!(approved.tags[0].name.as_str(), "Tool");
        let stored = PostgresAssetQuery::new(home.pool.clone())
            .get_asset_by_id(home.id, approved.asset.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.asset.photo, Some(draft.photo_id));
        assert_eq!(stored.tags, approved.tags);
        assert_eq!(home.details(draft.id).await, None);
        assert!(home.photo_exists(draft.photo_id).await);
    }

    #[sqlx::test]
    async fn a_location_given_with_the_approval_replaces_the_drafts_own(pool: PgPool) {
        let home = Home::new(pool).await;
        let stored = insert_asset(&home.pool, home.id, true).await;
        let shown = insert_asset(&home.pool, home.id, true).await;
        let spanner = insert_asset(&home.pool, home.id, false).await;

        for location in [Some(shown), None] {
            let draft = home.draft(in_container("Spanner", stored)).await;
            let approve = |location| {
                let approval = DraftApproval {
                    location: Some(location),
                    ..DraftApproval::default()
                };
                home.drafts.approve_draft(home.id, draft.id, approval)
            };

            let refused = approve(Some(spanner)).await;
            assert_eq!(refused, Err(DraftCommandError::LocationNotAContainer));
            assert_eq!(home.details(draft.id).await, Some(draft.details.clone()));

            let approved = approve(location).await.unwrap();
            assert_eq!(approved.asset.parent, location);
        }
    }

    #[sqlx::test]
    async fn only_the_revision_a_person_saw_can_be_approved(pool: PgPool) {
        let home = Home::new(pool).await;
        let drawer = insert_asset(&home.pool, home.id, true).await;
        let draft = home.draft(named("Spanner")).await;
        let approve = |revision| {
            let approval = DraftApproval {
                revision: Some(revision),
                location: Some(None),
            };
            home.drafts.approve_draft(home.id, draft.id, approval)
        };
        let moved = in_container("Spanner", drawer);
        let newer = home
            .drafts
            .edit_draft(home.id, draft.id, moved)
            .await
            .unwrap();

        let stale = approve(draft.revision).await;
        assert_eq!(stale, Err(DraftCommandError::ChangedMeanwhile));
        assert_eq!(home.details(draft.id).await.unwrap().location, Some(drawer));

        assert!(approve(newer).await.is_ok());
    }

    #[sqlx::test]
    async fn only_results_that_change_the_details_make_a_new_revision(pool: PgPool) {
        let home = Home::new(pool).await;
        let filled = home.waiting().await;
        home.finish(&home.claim().await.unwrap(), toolbox()).await;
        let everything = DraftEdits {
            description: Some(None),
            tags: Some(vec![]),
            is_container: Some(false),
            ..named("Spanner")
        };
        let edited = home.draft_in(DraftState::Waiting, everything).await;
        home.finish(&home.claim().await.unwrap(), toolbox()).await;

        let drafts = home.drafts.list_drafts(home.id).await.unwrap();
        assert_eq!(drafts[0].draft.revision, filled.revision.next());
        assert_eq!(drafts[1].draft.revision, edited.revision);
    }

    #[sqlx::test]
    async fn a_failed_approval_changes_nothing(pool: PgPool) {
        let home = Home::new(pool).await;
        let draft = home
            .draft(DraftEdits {
                name: Some(AssetName::parse("Spanner")),
                ..tagged(&["Tool"])
            })
            .await;
        // Removing the draft is the last step, so everything before it must be undone.
        sqlx::raw_sql(
            "CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql
                 AS $$ BEGIN RAISE EXCEPTION 'no'; END $$;
             CREATE TRIGGER fail BEFORE DELETE ON drafts EXECUTE FUNCTION fail();",
        )
        .execute(&home.pool)
        .await
        .unwrap();

        let approved = home
            .drafts
            .approve_draft(home.id, draft.id, DraftApproval::default())
            .await;

        assert!(matches!(approved, Err(DraftCommandError::Persist(_))));
        assert_eq!(home.asset_names().await, Vec::<String>::new());
        let tags = PostgresTags::new(home.pool.clone());
        assert_eq!(tags.list_tags(home.id, None).await, Ok(vec![]));
        assert_eq!(home.details(draft.id).await, Some(draft.details));
        assert!(home.photo_exists(draft.photo_id).await);
    }

    #[sqlx::test]
    async fn simultaneous_approvals_create_one_asset(pool: PgPool) {
        let home = Home::new(pool).await;

        for round in 1..=20 {
            let draft = home.draft(named("Spanner")).await;
            let approve = || {
                home.drafts
                    .approve_draft(home.id, draft.id, DraftApproval::default())
            };
            let (a, b) = tokio::join!(approve(), approve());

            assert!(a.is_ok() != b.is_ok());
            assert_eq!(a.and(b), Err(DraftCommandError::NotFound));
            assert_eq!(home.asset_names().await.len(), round);
        }
    }

    #[sqlx::test]
    async fn approving_races_safely_with_discarding(pool: PgPool) {
        let home = Home::new(pool).await;

        for _ in 0..20 {
            let draft = home.draft(named("Spanner")).await;
            let (approved, discarded) = tokio::join!(
                home.drafts
                    .approve_draft(home.id, draft.id, DraftApproval::default()),
                home.drafts.discard_draft(home.id, draft.id),
            );

            let was_approved = approved.is_ok();
            assert!(was_approved != discarded.is_ok());
            let lost = approved.map(|_| ()).and(discarded);
            assert_eq!(lost, Err(DraftCommandError::NotFound));
            assert_eq!(home.photo_exists(draft.photo_id).await, was_approved);
        }
    }

    #[sqlx::test]
    async fn an_edit_during_approval_is_in_the_asset_or_refused(pool: PgPool) {
        let home = Home::new(pool).await;

        for _ in 0..20 {
            let draft = home.draft(named("Spanner")).await;
            let (approved, edited) = tokio::join!(
                home.drafts
                    .approve_draft(home.id, draft.id, DraftApproval::default()),
                home.drafts.edit_draft(home.id, draft.id, named("Wrench")),
            );

            let expected = match edited {
                Ok(_) => "Wrench",
                Err(e) => {
                    assert_eq!(e, DraftCommandError::NotFound);
                    "Spanner"
                }
            };
            assert_eq!(approved.unwrap().asset.name.as_str(), expected);
        }
    }

    #[sqlx::test]
    async fn approving_races_safely_with_losing_its_location(pool: PgPool) {
        let home = Home::new(pool).await;

        for _ in 0..20 {
            let drawer = insert_asset(&home.pool, home.id, true).await;
            let draft = home.draft(in_container("Spanner", drawer)).await;
            let (approved, unmarked) = tokio::join!(
                home.drafts
                    .approve_draft(home.id, draft.id, DraftApproval::default()),
                home.assets.update_asset(home.id, drawer, unmark()),
            );
            match approved {
                Ok(_) => assert_eq!(unmarked, Err(AssetCommandError::ContainerNotEmpty)),
                Err(e) => {
                    assert_eq!(e, DraftCommandError::LocationNotAContainer);
                    assert_eq!(unmarked, Ok(()));
                    assert_eq!(home.details(draft.id).await, Some(draft.details));
                }
            }

            let shelf = insert_asset(&home.pool, home.id, true).await;
            let draft = home.draft(in_container("Drill", shelf)).await;
            let (deleted, approved) = tokio::join!(
                home.assets.delete_asset(home.id, shelf),
                home.drafts
                    .approve_draft(home.id, draft.id, DraftApproval::default()),
            );
            match approved {
                Ok(_) => assert_eq!(deleted, Err(AssetCommandError::HasChildren)),
                Err(e) => {
                    assert_eq!(e, DraftCommandError::LocationNotFound);
                    assert_eq!(deleted, Ok(()));
                    assert_eq!(home.details(draft.id).await, Some(draft.details));
                }
            }
        }
    }

    #[sqlx::test]
    async fn everything_at_once_never_deadlocks(pool: PgPool) {
        let home = Home::new(pool).await;
        let tags = PostgresTags::new(home.pool.clone());
        let ensure = async |name| tags.ensure_tag(home.id, TagName::from(name)).await;
        let (tool, metal) = (
            ensure("Tool").await.unwrap(),
            ensure("Metal").await.unwrap(),
        );
        let (tool, metal) = (tool.id, metal.id);

        for round in 0..30 {
            let drawer = insert_asset(&home.pool, home.id, true).await;
            let first = home.draft(in_container("Spanner", drawer)).await;
            let second = share_photo(&home.pool, &first).await;
            let spanner = insert_asset(&home.pool, home.id, false).await;
            for _ in 0..3 {
                home.draft_in(DraftState::Failed, DraftEdits::default())
                    .await;
            }
            for _ in 0..2 {
                home.group_photo().await;
            }
            claimed_kinds(&home, 2).await;
            // Whichever is added first is the one being finished.
            let (own, shelf) = if round % 2 == 0 {
                let own = home.waiting().await.id;
                (own, home.group_photo().await.id)
            } else {
                let shelf = home.group_photo().await.id;
                (home.waiting().await.id, shelf)
            };
            let claim = home.claim().await.unwrap();
            let outcome = match claim.entry.kind() {
                EntryKind::Draft => toolbox(),
                EntryKind::GroupPhoto => things(&["fork", "knife"]),
            };
            let (
                finished,
                renewed,
                taken,
                retried,
                shelf_retried,
                all_retried,
                again,
                approved,
                discarded,
                edited,
                unmarked,
                deleted,
                improved,
                retagged,
                shelf_discarded,
                claimed,
            ) = tokio::join!(
                home.drafts.finish(&claim, outcome.clone()),
                home.drafts.renew_claim(&claim),
                home.drafts.take_over_claim(Duration::ZERO),
                home.drafts.retry_draft(home.id, own),
                home.drafts.retry_group_photo(home.id, shelf),
                home.drafts.retry_failed(home.id),
                home.drafts.retry_failed(home.id),
                home.drafts
                    .approve_draft(home.id, first.id, DraftApproval::default()),
                home.drafts.discard_draft(home.id, second),
                home.drafts
                    .edit_draft(home.id, first.id, in_container("Drill", drawer)),
                home.assets.update_asset(home.id, drawer, unmark()),
                home.assets.delete_asset(home.id, drawer),
                home.assets.update_asset(home.id, spanner, improve(drawer)),
                tags.set_asset_tags(home.id, spanner, vec![metal, tool]),
                home.drafts.discard_group_photo(home.id, shelf),
                home.drafts.claim_next(),
            );

            assert_eq!((finished, retagged), (Ok(()), Ok(())));
            assert!(renewed.is_ok());
            assert_eq!((retried, all_retried, again), (Ok(()), Ok(()), Ok(())));
            if let Some(taken) = taken.unwrap() {
                home.finish(&taken, outcome).await;
            }
            assert_eq!(discarded, Ok(()));
            for error in [approved.err(), edited.err()].into_iter().flatten() {
                assert!(!matches!(error, DraftCommandError::Persist(_)), "{error}");
            }
            for error in [unmarked.err(), deleted.err(), improved.err()]
                .into_iter()
                .flatten()
            {
                assert!(!matches!(error, AssetCommandError::Persist(_)), "{error}");
            }
            assert!(home.photo_exists(first.photo_id).await);
            for result in [shelf_retried, shelf_discarded] {
                assert!(matches!(result, Ok(()) | Err(DraftCommandError::NotFound)));
            }
            if let Some(claimed) = claimed.unwrap() {
                home.finish(&claimed, given_up()).await;
            }
            while let Some(claim) = home.claim().await {
                home.finish(&claim, given_up()).await;
            }
        }
    }

    #[sqlx::test]
    async fn a_photo_outlives_its_drafts_while_an_asset_uses_it(pool: PgPool) {
        let home = Home::new(pool).await;
        let first = home.draft(named("Shelf")).await;
        let second = share_photo(&home.pool, &first).await;
        let approved = home
            .drafts
            .approve_draft(home.id, first.id, DraftApproval::default())
            .await
            .unwrap();

        home.drafts.discard_draft(home.id, second).await.unwrap();
        assert!(home.photo_exists(first.photo_id).await);

        // Deleting an asset only marks it as deleted, so its photo stays with it.
        home.assets
            .delete_asset(home.id, approved.asset.id)
            .await
            .unwrap();
        assert!(home.photo_exists(first.photo_id).await);
    }

    fn retry_after(delay: Duration) -> QueueOutcome {
        QueueOutcome::Failed(FailedAttempt {
            retry_after: Some(delay),
        })
    }

    fn given_up() -> QueueOutcome {
        QueueOutcome::Failed(FailedAttempt { retry_after: None })
    }

    #[sqlx::test]
    async fn a_postponed_draft_keeps_its_place_and_its_attempts(pool: PgPool) {
        let home = Home::new(pool).await;
        let first = home.waiting().await;
        home.waiting().await;
        let unreachable = Some(ModelProblem::Unreachable);
        let refused = Some(ModelProblem::Refused);
        for (outcome, problem, attempts) in [
            (
                QueueOutcome::Postponed(ModelProblem::Unreachable),
                unreachable,
                0,
            ),
            (QueueOutcome::Postponed(ModelProblem::Refused), refused, 0),
            (QueueOutcome::Interrupted, refused, 0),
            (given_up(), None, 1),
        ] {
            let claim = home.claim().await.unwrap();
            assert_eq!(claimed_draft(&claim).id, first.id);
            home.finish(&claim, outcome).await;
            let found = home.drafts.get_draft(home.id, first.id).await;
            let draft = found.unwrap().unwrap().draft;
            assert_eq!((draft.model_problem, draft.attempts), (problem, attempts));
        }
    }

    fn toolbox() -> QueueOutcome {
        let suggested = SuggestedDetails::new("Toolbox", "Red", &["Storage"], true);
        QueueOutcome::DraftReady(Some(suggested))
    }

    const MINUTE: Duration = Duration::from_secs(60);

    fn claimed_draft(claim: &QueueClaim) -> &Draft {
        match &claim.entry {
            QueueEntry::Draft(draft) => draft,
            QueueEntry::GroupPhoto(photo) => panic!("claimed {photo:?}"),
        }
    }

    fn claimed_id(claim: Option<QueueClaim>) -> Option<DraftId> {
        claim.map(|claim| claimed_draft(&claim).id)
    }

    #[sqlx::test]
    async fn waiting_drafts_are_claimed_one_at_a_time_oldest_first(pool: PgPool) {
        let home = Home::new(pool).await;
        home.draft(DraftEdits::default()).await;
        let first = home.waiting().await;
        let second = home.waiting().await;

        let claim = home.claim().await.unwrap();
        assert_eq!(claimed_draft(&claim).state, DraftState::Processing);
        assert_eq!(claimed_draft(&claim).id, first.id);
        assert_eq!(home.state(first.id).await, Some(DraftState::Processing));
        assert_eq!(home.claim().await, None);

        home.finish(&claim, toolbox()).await;
        assert_eq!(home.state(first.id).await, Some(DraftState::Ready));
        let claim = home.claim().await.unwrap();
        assert_eq!(claimed_draft(&claim).id, second.id);
        home.finish(&claim, given_up()).await;
        assert_eq!(home.state(second.id).await, Some(DraftState::Failed));
        assert_eq!(home.claim().await, None);
    }

    #[sqlx::test]
    async fn a_draft_waiting_to_retry_lets_others_go_first(pool: PgPool) {
        let home = Home::new(pool).await;
        let failing = home.waiting().await;
        let claim = home.claim().await.unwrap();
        assert_eq!(claimed_draft(&claim).attempts, 1);
        home.finish(&claim, retry_after(5 * MINUTE)).await;
        assert_eq!(home.state(failing.id).await, Some(DraftState::Waiting));

        home.time_passes(4 * MINUTE).await;
        let newer = home.waiting().await;
        home.time_passes(MINUTE).await;
        let claim = home.claim().await.unwrap();
        assert_eq!(claimed_draft(&claim).id, newer.id);
        home.finish(&claim, toolbox()).await;

        let claim = home.claim().await.unwrap();
        assert_eq!(
            (claimed_draft(&claim).id, claimed_draft(&claim).attempts),
            (failing.id, 2)
        );
        home.finish(&claim, retry_after(MINUTE)).await;
        assert_eq!(home.claim().await, None);
    }

    #[sqlx::test]
    async fn only_failed_drafts_are_retried_with_all_their_attempts(pool: PgPool) {
        let home = Home::new(pool).await;
        let elsewhere = insert_tenant(&home.pool).await;
        let ready = home.draft(DraftEdits::default()).await;
        let mut failed = Vec::new();
        for name in ["Spanner", "Drill"] {
            let draft = home.draft_in(DraftState::Waiting, named(name)).await;
            let claim = home.claim().await.unwrap();
            home.finish(&claim, given_up()).await;
            failed.push(draft);
        }
        let retry = |tenant, id| home.drafts.retry_draft(tenant, id);

        let foreign = retry(elsewhere, failed[0].id).await;
        assert_eq!(foreign, Err(DraftCommandError::NotFound));
        assert_eq!(home.drafts.retry_failed(elsewhere).await, Ok(()));
        assert_eq!(retry(home.id, ready.id).await, Ok(()));
        assert_eq!(home.claim().await, None);

        assert_eq!(retry(home.id, failed[1].id).await, Ok(()));
        let claim = home.claim().await.unwrap();
        assert_eq!(
            (claimed_draft(&claim).id, claimed_draft(&claim).attempts),
            (failed[1].id, 1)
        );
        assert_eq!(claimed_draft(&claim).details, failed[1].details);
        assert_eq!(retry(home.id, failed[1].id).await, Ok(()));
        assert_eq!(home.state(failed[1].id).await, Some(DraftState::Processing));
        home.finish(&claim, toolbox()).await;

        assert_eq!(home.drafts.retry_failed(home.id).await, Ok(()));
        assert_eq!(home.state(ready.id).await, Some(DraftState::Ready));
        assert_eq!(claimed_id(home.claim().await), Some(failed[0].id));
    }

    #[sqlx::test]
    async fn servers_claiming_at_once_get_one_draft_between_them(pool: PgPool) {
        let home = Home::new(pool.clone()).await;
        let other_server = PostgresDrafts::new(pool);
        for _ in 0..40 {
            home.waiting().await;
        }

        for _ in 0..40 {
            let (a, b, c) = tokio::join!(
                home.drafts.claim_next(),
                other_server.claim_next(),
                home.drafts.claim_next(),
            );
            let claimed: Vec<_> = [a, b, c].into_iter().filter_map(Result::unwrap).collect();
            assert_eq!(claimed.len(), 1);
            home.finish(&claimed[0], toolbox()).await;
        }
        assert_eq!(home.claim().await, None);
    }

    #[sqlx::test]
    async fn a_draft_discarded_while_claimed_holds_the_queue_until_it_is_finished(pool: PgPool) {
        let home = Home::new(pool).await;
        let discarded = home.waiting().await;
        let next = home.waiting().await;
        let claim = home.claim().await.unwrap();
        assert_eq!(claimed_draft(&claim).id, discarded.id);

        home.drafts
            .discard_draft(home.id, discarded.id)
            .await
            .unwrap();
        assert_eq!(home.claim().await, None);

        home.finish(&claim, toolbox()).await;
        assert_eq!(home.state(discarded.id).await, None);
        assert_eq!(claimed_id(home.claim().await), Some(next.id));
    }

    #[sqlx::test]
    async fn an_interrupted_draft_is_claimed_again_without_counting_the_attempt(pool: PgPool) {
        let home = Home::new(pool).await;
        let draft = home.waiting().await;
        home.waiting().await;
        let claim = home.claim().await.unwrap();

        home.finish(&claim, QueueOutcome::Interrupted).await;

        assert_eq!(home.state(draft.id).await, Some(DraftState::Waiting));
        let again = home.claim().await.unwrap();
        assert_eq!(
            (claimed_draft(&again).id, claimed_draft(&again).attempts),
            (draft.id, 1)
        );
    }

    #[sqlx::test]
    async fn a_claim_is_taken_over_only_once_its_server_goes_silent(pool: PgPool) {
        let home = Home::new(pool.clone()).await;
        let draft = home.waiting().await;
        home.waiting().await;
        let claim = home.claim().await.unwrap();
        let other_server = PostgresDrafts::new(pool);

        for _ in 0..3 {
            home.time_passes(MINUTE - Duration::from_secs(5)).await;
            assert_eq!(other_server.take_over_claim(MINUTE).await, Ok(None));
            assert_eq!(home.drafts.renew_claim(&claim).await, Ok(true));
        }
        home.time_passes(MINUTE).await;
        let (a, b) = tokio::join!(
            other_server.take_over_claim(MINUTE),
            home.drafts.take_over_claim(MINUTE),
        );

        let taken: Vec<_> = [a, b].into_iter().filter_map(Result::unwrap).collect();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].entry, claim.entry);
        assert_eq!(home.drafts.renew_claim(&claim).await, Ok(false));
        assert_eq!(home.claim().await, None);

        home.finish(&taken[0], retry_after(Duration::ZERO)).await;
        assert_eq!(home.state(draft.id).await, Some(DraftState::Waiting));
    }

    #[sqlx::test]
    async fn a_late_outcome_changes_neither_the_draft_nor_the_newer_claim(pool: PgPool) {
        let home = Home::new(pool).await;
        let draft = home.waiting().await;
        let lost = home.claim().await.unwrap();
        home.time_passes(MINUTE).await;
        let taken = home.drafts.take_over_claim(MINUTE).await.unwrap().unwrap();

        home.finish(&lost, toolbox()).await;
        assert_eq!(home.state(draft.id).await, Some(DraftState::Processing));
        home.finish(&taken, retry_after(Duration::ZERO)).await;
        let newer = home.claim().await.unwrap();
        home.finish(&lost, toolbox()).await;

        assert_eq!(home.state(draft.id).await, Some(DraftState::Processing));
        assert_eq!(home.details(draft.id).await, Some(DraftDetails::default()));
        assert_eq!(home.drafts.renew_claim(&newer).await, Ok(true));
    }

    #[sqlx::test]
    async fn a_draft_discarded_after_a_crash_lets_the_next_one_be_claimed(pool: PgPool) {
        let home = Home::new(pool).await;
        let discarded = home.waiting().await;
        let next = home.waiting().await;
        home.claim().await.unwrap();
        home.drafts
            .discard_draft(home.id, discarded.id)
            .await
            .unwrap();
        home.time_passes(MINUTE).await;

        assert_eq!(home.drafts.take_over_claim(MINUTE).await, Ok(None));

        assert_eq!(claimed_id(home.claim().await), Some(next.id));
    }

    #[sqlx::test]
    async fn suggested_text_that_postgres_cannot_hold_is_cleaned_up(pool: PgPool) {
        let home = Home::new(pool).await;
        let draft = home.waiting().await;
        let claim = home.claim().await.unwrap();
        let suggested = SuggestedDetails::new("Tool\0box", "Red\0\nSteel", &["Stor\0age"], true);

        home.finish(&claim, QueueOutcome::DraftReady(Some(suggested)))
            .await;

        let details = home.details(draft.id).await.unwrap();
        assert_eq!(details.description, AssetDescription::parse("Red\nSteel"));
    }

    #[sqlx::test]
    async fn an_edit_made_as_a_result_arrives_always_wins(pool: PgPool) {
        let home = Home::new(pool).await;

        for _ in 0..30 {
            let draft = home.waiting().await;
            let claim = home.claim().await.unwrap();
            assert_eq!(claimed_draft(&claim).id, draft.id);
            let (finished, edited) = tokio::join!(
                home.drafts.finish(&claim, toolbox()),
                home.drafts.edit_draft(home.id, draft.id, named("Spanner")),
            );
            assert_eq!(finished, Ok(()));
            assert!(edited.is_ok());

            let details = home.details(draft.id).await.unwrap();
            assert_eq!(details.name, AssetName::parse("Spanner"));
            assert_eq!(details.edited, BTreeSet::from([DraftField::Name]));
            assert_eq!(details.description, AssetDescription::parse("Red"));
            assert_eq!(details.tags, [TagName::from("Storage")]);
            assert!(details.is_container);
        }
    }

    fn things(names: &[&str]) -> QueueOutcome {
        let photos = names.iter().map(|name| photo(name)).collect();
        QueueOutcome::GroupPhotoSplit(SplitPhoto::Things(photos))
    }

    fn whole(state: DraftState) -> QueueOutcome {
        QueueOutcome::GroupPhotoSplit(SplitPhoto::Whole(state))
    }

    async fn claimed_kinds(home: &Home, times: usize) -> Vec<EntryKind> {
        let mut kinds = Vec::new();
        for _ in 0..times {
            let claim = home.claim().await.unwrap();
            kinds.push(claim.entry.kind());
            home.finish(&claim, given_up()).await;
        }
        kinds
    }

    #[sqlx::test]
    async fn an_added_group_photo_can_be_read_only_in_its_tenant(pool: PgPool) {
        let home = Home::new(pool).await;
        let elsewhere = insert_tenant(&home.pool).await;
        let drawer = insert_asset(&home.pool, home.id, true).await;
        let spanner = insert_asset(&home.pool, home.id, false).await;
        let add = |location| {
            home.drafts
                .add_group_photo(home.id, home.ada, photo("shelf"), location)
        };

        let added = add(Some(drawer)).await.unwrap();

        assert_eq!(added.author.as_str(), "ada@example.com");
        assert_eq!(added.group_photo.location, Some(drawer));
        assert_eq!(added.group_photo.state, GroupPhotoState::Waiting);
        let id = added.group_photo.id;
        let stored = home.drafts.get_photo(home.id, added.group_photo.photo_id);
        assert_eq!(stored.await, Ok(Some(photo("shelf"))));
        assert_eq!(home.drafts.get_group_photo(elsewhere, id).await, Ok(None));
        assert_eq!(home.drafts.list_group_photos(elsewhere).await, Ok(vec![]));
        let foreign = home.drafts.discard_group_photo(elsewhere, id).await;
        assert_eq!(foreign, Err(DraftCommandError::NotFound));
        let found = home.drafts.get_group_photo(home.id, id).await;
        assert_eq!(found, Ok(Some(added.clone())));

        let refused = add(Some(spanner)).await;
        assert_eq!(refused, Err(DraftCommandError::LocationNotAContainer));
        let listed = home.drafts.list_group_photos(home.id).await;
        assert_eq!(listed, Ok(vec![added]));
    }

    #[sqlx::test]
    async fn splitting_replaces_the_group_photo_and_its_original_with_waiting_drafts(pool: PgPool) {
        let home = Home::new(pool).await;
        let drawer = insert_asset(&home.pool, home.id, true).await;
        let added = home
            .drafts
            .add_group_photo(home.id, home.ada, photo("shelf"), Some(drawer))
            .await
            .unwrap();
        let claim = home.claim().await.unwrap();

        home.finish(&claim, things(&["fork", "knife"])).await;

        let drafts = home.drafts.list_drafts(home.id).await.unwrap();
        assert_eq!(drafts.len(), 2);
        for (found, name) in drafts.iter().zip(["fork", "knife"]) {
            assert_eq!(found.author, added.author);
            assert_eq!(found.draft.state, DraftState::Waiting);
            let details = DraftDetails::at_upload(Some(drawer));
            assert_eq!(found.draft.details, details);
            let stored = home.drafts.get_photo(home.id, found.draft.photo_id).await;
            assert_eq!(stored, Ok(Some(photo(name))));
        }
        let original = added.group_photo;
        assert_eq!(home.group_photo_state(original.id).await, None);
        assert!(!home.photo_exists(original.photo_id).await);
        assert_eq!(claimed_id(home.claim().await), Some(drafts[0].draft.id));
    }

    #[sqlx::test]
    async fn a_photo_that_is_not_split_moves_to_one_draft(pool: PgPool) {
        let home = Home::new(pool).await;
        for state in [DraftState::Waiting, DraftState::Ready] {
            let original = home.group_photo().await;
            let claim = home.claim().await.unwrap();

            home.finish(&claim, whole(state)).await;

            let drafts = home.drafts.list_drafts(home.id).await.unwrap();
            assert_eq!(drafts.len(), 1);
            assert_eq!(drafts[0].draft.photo_id, original.photo_id);
            assert_eq!(drafts[0].draft.state, state);
            assert!(home.photo_exists(original.photo_id).await);
            assert_eq!(home.group_photo_state(original.id).await, None);
            let id = drafts[0].draft.id;
            home.drafts.discard_draft(home.id, id).await.unwrap();
            assert!(!home.photo_exists(original.photo_id).await);
        }
    }

    #[sqlx::test]
    async fn a_failed_split_changes_nothing(pool: PgPool) {
        let home = Home::new(pool).await;
        let original = home.group_photo().await;
        let claim = home.claim().await.unwrap();
        // Deleting the original is the last step, so everything before it must be undone.
        sqlx::raw_sql(
            "CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql
                 AS $$ BEGIN RAISE EXCEPTION 'no'; END $$;
             CREATE TRIGGER fail BEFORE DELETE ON photos EXECUTE FUNCTION fail();",
        )
        .execute(&home.pool)
        .await
        .unwrap();

        let split = home.drafts.finish(&claim, things(&["fork", "knife"])).await;

        assert!(matches!(split, Err(DraftCommandError::Persist(_))));
        assert_eq!(home.drafts.list_drafts(home.id).await, Ok(vec![]));
        let state = home.group_photo_state(original.id).await;
        assert_eq!(state, Some(GroupPhotoState::Processing));
        assert!(home.photo_exists(original.photo_id).await);
        assert_eq!(home.drafts.renew_claim(&claim).await, Ok(true));
    }

    #[sqlx::test]
    async fn drafts_and_group_photos_share_one_claim_and_the_longest_due_goes_first(pool: PgPool) {
        use EntryKind::{Draft, GroupPhoto};
        let home = Home::new(pool).await;
        for kind in [Draft, GroupPhoto, GroupPhoto, Draft] {
            match kind {
                Draft => home.waiting().await.id.into(),
                GroupPhoto => i64::from(home.group_photo().await.id),
            };
        }

        let claim = home.claim().await.unwrap();
        assert_eq!(claim.entry.kind(), Draft);
        assert_eq!(home.claim().await, None);
        home.finish(&claim, given_up()).await;
        let claim = home.claim().await.unwrap();
        assert_eq!(claim.entry.kind(), GroupPhoto);
        assert_eq!(home.claim().await, None);
        home.finish(&claim, retry_after(MINUTE)).await;

        assert_eq!(claimed_kinds(&home, 2).await, [GroupPhoto, Draft]);
        assert_eq!(home.claim().await, None);
        home.time_passes(MINUTE).await;
        assert_eq!(claimed_kinds(&home, 1).await, [GroupPhoto]);
    }

    #[sqlx::test]
    async fn a_group_photo_keeps_its_attempts_like_a_draft(pool: PgPool) {
        let home = Home::new(pool).await;
        let id = home.group_photo().await.id;
        let unreachable = Some(ModelProblem::Unreachable);
        for (outcome, state, problem, attempts) in [
            (
                QueueOutcome::Postponed(ModelProblem::Unreachable),
                GroupPhotoState::Waiting,
                unreachable,
                0,
            ),
            (
                QueueOutcome::Interrupted,
                GroupPhotoState::Waiting,
                unreachable,
                0,
            ),
            (
                retry_after(Duration::ZERO),
                GroupPhotoState::Waiting,
                None,
                1,
            ),
            (given_up(), GroupPhotoState::Failed, None, 2),
        ] {
            let claim = home.claim().await.unwrap();
            home.finish(&claim, outcome).await;
            let found = home.drafts.get_group_photo(home.id, id).await;
            let found = found.unwrap().unwrap().group_photo;
            assert_eq!(
                (found.state, found.model_problem, found.attempts),
                (state, problem, attempts)
            );
        }
        assert_eq!(home.claim().await, None);
    }

    #[sqlx::test]
    async fn only_a_failed_group_photo_is_retried_and_not_the_draft_with_its_id(pool: PgPool) {
        let home = Home::new(pool).await;
        let elsewhere = insert_tenant(&home.pool).await;
        let draft = home.waiting().await.id;
        let photo = home.group_photo().await.id;
        assert_eq!(i64::from(draft), i64::from(photo));
        claimed_kinds(&home, 2).await;
        let retry = |tenant, id| home.drafts.retry_group_photo(tenant, id);

        let foreign = retry(elsewhere, photo).await;
        assert_eq!(foreign, Err(DraftCommandError::NotFound));
        assert_eq!(home.claim().await, None);

        assert_eq!(retry(home.id, photo).await, Ok(()));
        let claim = home.claim().await.unwrap();
        assert_eq!(
            (claim.entry.kind(), claim.entry.attempts()),
            (EntryKind::GroupPhoto, 1)
        );
        assert_eq!(home.state(draft).await, Some(DraftState::Failed));
        assert_eq!(retry(home.id, photo).await, Ok(()));
        let state = home.group_photo_state(photo).await;
        assert_eq!(state, Some(GroupPhotoState::Processing));
        home.finish(&claim, things(&["fork"])).await;
        let gone = retry(home.id, photo).await;
        assert_eq!(gone, Err(DraftCommandError::NotFound));
    }

    #[sqlx::test]
    async fn every_failed_draft_and_group_photo_in_one_tenant_is_retried_together(pool: PgPool) {
        use EntryKind::{Draft, GroupPhoto};
        let home = Home::new(pool).await;
        let elsewhere = insert_tenant(&home.pool).await;
        home.group_photo().await;
        home.waiting().await;
        home.group_photo().await;
        claimed_kinds(&home, 3).await;
        assert_eq!(home.claim().await, None);

        assert_eq!(home.drafts.retry_failed(elsewhere).await, Ok(()));
        assert_eq!(home.claim().await, None);

        assert_eq!(home.drafts.retry_failed(home.id).await, Ok(()));
        for kind in [Draft, GroupPhoto, GroupPhoto] {
            let claim = home.claim().await.unwrap();
            assert_eq!((claim.entry.kind(), claim.entry.attempts()), (kind, 1));
            home.finish(&claim, given_up()).await;
        }
        assert_eq!(home.claim().await, None);
    }

    #[sqlx::test]
    async fn a_group_photo_is_taken_over_and_late_results_for_it_are_ignored(pool: PgPool) {
        let home = Home::new(pool).await;
        let id = home.group_photo().await.id;
        let lost = home.claim().await.unwrap();
        home.time_passes(MINUTE).await;

        let taken = home.drafts.take_over_claim(MINUTE).await.unwrap().unwrap();

        assert_eq!(taken.entry, lost.entry);
        home.finish(&lost, things(&["late"])).await;
        let state = home.group_photo_state(id).await;
        assert_eq!(state, Some(GroupPhotoState::Processing));
        home.finish(&taken, things(&["fork"])).await;
        home.finish(&lost, things(&["late"])).await;
        assert_eq!(home.drafts.list_drafts(home.id).await.unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn a_group_photo_discarded_after_a_crash_lets_the_next_entry_be_claimed(pool: PgPool) {
        let home = Home::new(pool).await;
        let discarded = home.group_photo().await.id;
        let next = home.waiting().await;
        assert_eq!(i64::from(discarded), i64::from(next.id));
        home.claim().await.unwrap();
        home.drafts
            .discard_group_photo(home.id, discarded)
            .await
            .unwrap();
        home.time_passes(MINUTE).await;

        assert_eq!(home.drafts.take_over_claim(MINUTE).await, Ok(None));

        assert_eq!(claimed_id(home.claim().await), Some(next.id));
    }

    #[sqlx::test]
    async fn discarding_races_safely_with_a_split(pool: PgPool) {
        let home = Home::new(pool).await;
        for _ in 0..20 {
            let original = home.group_photo().await;
            let claim = home.claim().await.unwrap();

            let (discarded, finished) = tokio::join!(
                home.drafts.discard_group_photo(home.id, original.id),
                home.drafts.finish(&claim, things(&["fork", "knife"])),
            );

            assert_eq!(finished, Ok(()));
            let drafts = home.drafts.list_drafts(home.id).await.unwrap();
            let expected = match discarded {
                Ok(()) => 0,
                Err(error) => {
                    assert_eq!(error, DraftCommandError::NotFound);
                    2
                }
            };
            assert_eq!(drafts.len(), expected);
            assert!(!home.photo_exists(original.photo_id).await);
            for found in drafts {
                let id = found.draft.id;
                home.drafts.discard_draft(home.id, id).await.unwrap();
            }
        }
        assert_eq!(home.claim().await, None);
    }

    async fn migrate_up_to(pool: &PgPool, excluded: i64) {
        let mut before = sqlx::migrate!("./migrations");
        before.migrations.to_mut().retain(|m| m.version < excluded);
        before.run(pool).await.unwrap();
    }

    #[sqlx::test(migrations = false)]
    async fn drafts_from_before_the_queue_are_ready(pool: PgPool) {
        migrate_up_to(&pool, 20261228117000).await;
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        sqlx::query(
            "WITH photo AS (
                 INSERT INTO photos (tenant_id, media_type, bytes)
                 VALUES ($1, 'image/jpeg', 'x') RETURNING id
             )
             INSERT INTO drafts (tenant_id, photo_id, added_by) SELECT $1, id, $2 FROM photo",
        )
        .bind(i64::from(home))
        .bind(i64::from(ada))
        .execute(&pool)
        .await
        .unwrap();

        run_migrations(&pool).await.unwrap();

        let drafts = PostgresDrafts::new(pool);
        let listed = drafts.list_drafts(home).await.unwrap();
        assert_eq!(listed[0].draft.state, DraftState::Ready);
        assert_eq!(listed[0].draft.details, DraftDetails::default());
        assert_eq!(drafts.claim_next().await, Ok(None));
    }

    #[sqlx::test(migrations = false)]
    async fn waiting_drafts_and_a_held_claim_survive_making_room_for_other_entries(pool: PgPool) {
        migrate_up_to(&pool, 20261228180000).await;
        let home = Home::new(pool).await;
        let held = home.waiting().await;
        let next = home.waiting().await;
        sqlx::query("UPDATE drafts SET state = 'processing', attempts = 1 WHERE id = $1")
            .bind(i64::from(held.id))
            .execute(&home.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO draft_claim (draft_id) VALUES ($1)")
            .bind(i64::from(held.id))
            .execute(&home.pool)
            .await
            .unwrap();

        run_migrations(&home.pool).await.unwrap();

        assert_eq!(home.state(next.id).await, Some(DraftState::Waiting));
        assert_eq!(home.claim().await, None);
        home.time_passes(MINUTE).await;
        let taken = home.drafts.take_over_claim(MINUTE).await.unwrap().unwrap();
        assert_eq!(taken.entry.kind(), EntryKind::Draft);
        assert_eq!(claimed_draft(&taken).id, held.id);
        home.finish(&taken, given_up()).await;
        let claim = home.claim().await.unwrap();
        assert_eq!(claim.entry.kind(), EntryKind::Draft);
        assert_eq!(claimed_draft(&claim).id, next.id);
    }
}
