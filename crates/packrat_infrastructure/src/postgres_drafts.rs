use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use packrat_application::{
    AssetWithTags, DraftApproval, DraftCommandPort, DraftQueryPort, DraftWithAuthor,
    InboxCommandError, InboxQueryError, QueueOutcome,
};
use packrat_domain::asset::{AssetDescription, AssetId, AssetName};
use packrat_domain::draft::{
    Draft, DraftDetails, DraftEdits, DraftField, DraftId, DraftRevision, DraftState, ModelProblem,
};
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::{Email, UserId};
use sqlx::{PgConnection, PgExecutor};

use crate::postgres::{insert_asset, lock_parent};
use crate::postgres_inbox::{
    PostgresInbox, delete_unused_photo, insert_photo, persist_error, query_error,
};
use crate::postgres_queue::release_claim;
use crate::timestamp::from_db;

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
/// Lock order: photo, drafts, group photos, claim, location, tags.
async fn lock_photo(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<PhotoId, InboxCommandError> {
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
    .ok_or(InboxCommandError::NotFound)
}

/// Locks a draft and returns it as it was once the lock was held.
async fn lock_draft(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    id: DraftId,
) -> Result<Draft, InboxCommandError> {
    sqlx::query!(
        "SELECT id FROM drafts WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
        i64::from(tenant_id),
        i64::from(id),
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(persist_error)?
    .ok_or(InboxCommandError::NotFound)?;
    let row = fetch_draft(conn, tenant_id, id)
        .await
        .map_err(persist_error)?
        .ok_or(InboxCommandError::NotFound)?;
    let found = DraftWithAuthor::try_from(row).map_err(InboxCommandError::Persist)?;
    Ok(found.draft)
}

async fn store_details(
    conn: &mut PgConnection,
    id: DraftId,
    details: &DraftDetails,
) -> Result<DraftRevision, InboxCommandError> {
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
async fn delete_draft(conn: &mut PgConnection, id: DraftId) -> Result<(), InboxCommandError> {
    let deleted = sqlx::query!("DELETE FROM drafts WHERE id = $1", i64::from(id))
        .execute(conn)
        .await
        .map_err(persist_error)?;
    if deleted.rows_affected() == 0 {
        return Err(InboxCommandError::NotFound);
    }
    Ok(())
}

pub(crate) async fn insert_draft(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    added_by: UserId,
    photo_id: PhotoId,
    details: &DraftDetails,
    state: DraftState,
) -> Result<DraftWithAuthor, InboxCommandError> {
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
    row.try_into().map_err(InboxCommandError::Persist)
}

pub(crate) async fn start_draft(
    conn: &mut PgConnection,
    id: DraftId,
) -> Result<(), InboxCommandError> {
    sqlx::query!(
        "UPDATE drafts SET state = 'processing', attempts = attempts + 1 WHERE id = $1",
        i64::from(id),
    )
    .execute(conn)
    .await
    .map(|_| ())
    .map_err(persist_error)
}

// Looks in every workspace, as the queue serves them all.
pub(crate) async fn find_draft(
    conn: &mut PgConnection,
    id: DraftId,
) -> Result<Option<Draft>, InboxCommandError> {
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
        .map_err(InboxCommandError::Persist)
}

impl PostgresInbox {
    pub(crate) async fn finish_draft(
        &self,
        token: i64,
        draft: &Draft,
        outcome: QueueOutcome,
    ) -> Result<(), InboxCommandError> {
        if let QueueOutcome::GroupPhotoSplit(_) | QueueOutcome::TagsSuggested(_) = outcome {
            return Err(InboxCommandError::Persist(
                "a draft can only end with details".into(),
            ));
        }
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let found = match lock_draft(&mut tx, draft.tenant_id, draft.id).await {
            Err(InboxCommandError::NotFound) => None,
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
impl DraftCommandPort for PostgresInbox {
    async fn add_draft(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        details: DraftDetails,
        state: DraftState,
    ) -> Result<DraftWithAuthor, InboxCommandError> {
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
    ) -> Result<DraftRevision, InboxCommandError> {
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
    ) -> Result<AssetWithTags, InboxCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let photo_id = lock_photo(&mut tx, tenant_id, id).await?;
        let Draft {
            mut details,
            revision,
            ..
        } = lock_draft(&mut tx, tenant_id, id).await?;
        if approval.revision.is_some_and(|seen| seen != revision) {
            return Err(InboxCommandError::ChangedMeanwhile);
        }
        if let Some(location) = approval.location {
            details.location = location;
        }
        let new_asset = details
            .into_new_asset()
            .ok_or(InboxCommandError::NameMissing)?;
        let approved = insert_asset(&mut tx, tenant_id, new_asset, Some(photo_id)).await?;
        delete_draft(&mut tx, id).await?;
        tx.commit().await.map_err(persist_error)?;
        Ok(approved)
    }

    async fn replace_draft_photo(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        seen: &Photo,
        edited: Photo,
    ) -> Result<(), InboxCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let photo_id = lock_photo(&mut tx, tenant_id, id).await?;
        let replaced = sqlx::query!(
            "UPDATE photos SET media_type = $1, bytes = $2 WHERE id = $3 AND bytes = $4",
            edited.format().media_type(),
            edited.bytes(),
            i64::from(photo_id),
            seen.bytes(),
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;
        if replaced.rows_affected() == 0 {
            return Err(InboxCommandError::ChangedMeanwhile);
        }
        tx.commit().await.map_err(persist_error)
    }

    async fn retry_draft(&self, tenant_id: TenantId, id: DraftId) -> Result<(), InboxCommandError> {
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
    ) -> Result<(), InboxCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        // Without the lock, discarding a shared photo's last drafts at once would orphan it.
        let photo_id = lock_photo(&mut tx, tenant_id, id).await?;
        delete_draft(&mut tx, id).await?;
        delete_unused_photo(&mut tx, photo_id).await?;
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl DraftQueryPort for PostgresInbox {
    async fn list_drafts(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<DraftWithAuthor>, InboxQueryError> {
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
        .map_err(query_error)?;
        rows.into_iter()
            .map(|row| row.try_into().map_err(InboxQueryError::Infrastructure))
            .collect()
    }

    async fn get_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<Option<DraftWithAuthor>, InboxQueryError> {
        let row = fetch_draft(&self.pool, tenant_id, id)
            .await
            .map_err(query_error)?;
        row.map(|row| row.try_into().map_err(InboxQueryError::Infrastructure))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use packrat_application::{
        AssetCommandError, AssetCommandPort, AssetQueryPort, PhotoQueryPort, QueuePort,
        SuggestedDetails, TagQueryPort,
    };
    use sqlx::PgPool;

    use super::*;
    use crate::postgres::{PostgresAssetQuery, run_migrations};
    use crate::postgres_inbox_testing::{insert_asset, *};
    use crate::postgres_tags::PostgresTags;

    #[sqlx::test]
    async fn an_added_draft_and_its_photo_can_be_read_only_in_its_tenant(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let elsewhere = insert_tenant(&pool).await;
        let drafts = PostgresInbox::new(pool);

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
        let drafts = PostgresInbox::new(pool);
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
        let drafts = PostgresInbox::new(pool.clone());

        for (location, error) in [
            (spanner, InboxCommandError::LocationNotAContainer),
            (foreign, InboxCommandError::LocationNotFound),
            (deleted, InboxCommandError::LocationNotFound),
            (AssetId::from(999), InboxCommandError::LocationNotFound),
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
        let drafts = PostgresInbox::new(pool);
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
    async fn a_photo_is_replaced_only_if_it_is_still_the_one_seen(pool: PgPool) {
        let home = Home::new(pool.clone()).await;
        let elsewhere = insert_tenant(&pool).await;
        let draft = home.draft(DraftEdits::default()).await;
        let replace = |tenant_id, edited| {
            let seen = photo("spanner");
            let drafts = &home.drafts;
            async move {
                drafts
                    .replace_draft_photo(tenant_id, draft.id, &seen, photo(edited))
                    .await
            }
        };

        assert_eq!(
            replace(elsewhere, "stolen").await,
            Err(InboxCommandError::NotFound)
        );
        assert_eq!(replace(home.id, "turned").await, Ok(()));
        assert_eq!(
            replace(home.id, "turned twice").await,
            Err(InboxCommandError::ChangedMeanwhile)
        );
        assert_eq!(
            home.drafts.get_photo(home.id, draft.photo_id).await,
            Ok(Some(photo("turned")))
        );
    }

    #[sqlx::test]
    async fn discarding_deletes_the_draft_and_its_photo(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let elsewhere = insert_tenant(&pool).await;
        let drafts = PostgresInbox::new(pool);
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
            Err(InboxCommandError::NotFound)
        );
        assert_eq!(drafts.discard_draft(home, id).await, Ok(()));

        assert_eq!(drafts.get_draft(home, id).await, Ok(None));
        assert_eq!(drafts.get_photo(home, photo_id).await, Ok(None));
        assert_eq!(
            drafts.discard_draft(home, id).await,
            Err(InboxCommandError::NotFound)
        );
    }

    #[sqlx::test]
    async fn a_shared_photo_lasts_until_its_last_draft_is_discarded(pool: PgPool) {
        let ada = insert_user(&pool, "ada@example.com").await;
        let home = insert_tenant(&pool).await;
        let drafts = PostgresInbox::new(pool.clone());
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
        let drafts = PostgresInbox::new(pool.clone());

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
        assert_eq!(foreign.await, Err(InboxCommandError::NotFound));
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
            assert_eq!(refused, Err(InboxCommandError::LocationNotAContainer));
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
        assert_eq!(stale, Err(InboxCommandError::ChangedMeanwhile));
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

        assert!(matches!(approved, Err(InboxCommandError::Persist(_))));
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
            assert_eq!(a.and(b), Err(InboxCommandError::NotFound));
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
            assert_eq!(lost, Err(InboxCommandError::NotFound));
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
                    assert_eq!(e, InboxCommandError::NotFound);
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
                    assert_eq!(e, InboxCommandError::LocationNotAContainer);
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
                    assert_eq!(e, InboxCommandError::LocationNotFound);
                    assert_eq!(deleted, Ok(()));
                    assert_eq!(home.details(draft.id).await, Some(draft.details));
                }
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

        let drafts = PostgresInbox::new(pool);
        let listed = drafts.list_drafts(home).await.unwrap();
        assert_eq!(listed[0].draft.state, DraftState::Ready);
        assert_eq!(listed[0].draft.details, DraftDetails::default());
        assert_eq!(drafts.claim_next().await, Ok(None));
    }

    #[sqlx::test]
    async fn a_replaced_asset_photo_is_deleted_unless_it_is_still_used(pool: PgPool) {
        let home = Home::new(pool.clone()).await;
        let asset = insert_asset(&pool, home.id, false).await;
        let elsewhere = insert_tenant(&pool).await;
        let assets = PostgresAssetQuery::new(pool.clone());
        let set = |tenant_id, photo| home.assets.set_asset_photo(tenant_id, asset, photo);
        let stored = async || {
            let found = assets.get_asset_by_id(home.id, asset).await.unwrap();
            found.unwrap().asset.photo
        };

        let refused = set(elsewhere, Some(photo("front"))).await;
        assert_eq!(refused, Err(AssetCommandError::NotFound));
        assert_eq!(stored().await, None);

        set(home.id, Some(photo("front"))).await.unwrap();
        let front = stored().await.unwrap();
        let found = home.drafts.get_photo(home.id, front).await;
        assert_eq!(found, Ok(Some(photo("front"))));

        set(home.id, Some(photo("back"))).await.unwrap();
        let back = stored().await.unwrap();
        assert!(!home.photo_exists(front).await);

        sqlx::query("INSERT INTO drafts (tenant_id, photo_id, added_by) VALUES ($1, $2, $3)")
            .bind(i64::from(home.id))
            .bind(i64::from(back))
            .bind(i64::from(home.ada))
            .execute(&pool)
            .await
            .unwrap();
        set(home.id, None).await.unwrap();
        assert_eq!(stored().await, None);
        assert!(home.photo_exists(back).await);
    }
}
