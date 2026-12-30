use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use packrat_application::{
    GroupPhotoCommandPort, GroupPhotoQueryPort, GroupPhotoWithAuthor, InboxCommandError,
    InboxQueryError, QueueOutcome, SplitPhoto,
};
use packrat_domain::asset::AssetId;
use packrat_domain::draft::{DraftDetails, DraftState, ModelProblem};
use packrat_domain::group_photo::{GroupPhoto, GroupPhotoId, GroupPhotoState};
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tenant::TenantId;
use packrat_domain::user::{Email, UserId};
use sqlx::{PgConnection, PgExecutor};

use crate::postgres::lock_parent;
use crate::postgres_drafts::insert_draft;
use crate::postgres_inbox::{
    PostgresInbox, delete_unused_photo, insert_photo, persist_error, query_error,
};
use crate::postgres_queue::release_claim;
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

// Looks in every workspace if no tenant is given, as the queue serves them all.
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

pub(crate) async fn find_group_photo(
    conn: &mut PgConnection,
    id: GroupPhotoId,
) -> Result<Option<GroupPhoto>, InboxCommandError> {
    let row = fetch_group_photo(conn, None, id)
        .await
        .map_err(persist_error)?;
    row.map(|row| GroupPhotoWithAuthor::try_from(row).map(|found| found.group_photo))
        .transpose()
        .map_err(InboxCommandError::Persist)
}

pub(crate) async fn start_group_photo(
    conn: &mut PgConnection,
    id: GroupPhotoId,
) -> Result<(), InboxCommandError> {
    sqlx::query!(
        "UPDATE group_photos SET state = 'processing', attempts = attempts + 1 WHERE id = $1",
        i64::from(id),
    )
    .execute(conn)
    .await
    .map(|_| ())
    .map_err(persist_error)
}

// Locks in the order that `lock_photo` documents.
async fn lock_group_photo(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    id: GroupPhotoId,
) -> Result<PhotoId, InboxCommandError> {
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
    .ok_or(InboxCommandError::NotFound)?;
    sqlx::query!(
        "SELECT id FROM group_photos WHERE id = $1 FOR UPDATE",
        i64::from(id),
    )
    .fetch_optional(conn)
    .await
    .map_err(persist_error)?
    .ok_or(InboxCommandError::NotFound)?;
    Ok(photo_id.into())
}

async fn delete_group_photo(
    conn: &mut PgConnection,
    id: GroupPhotoId,
) -> Result<(), InboxCommandError> {
    sqlx::query!("DELETE FROM group_photos WHERE id = $1", i64::from(id))
        .execute(conn)
        .await
        .map(|_| ())
        .map_err(persist_error)
}

async fn replace_with_drafts(
    conn: &mut PgConnection,
    group_photo: &GroupPhoto,
    split: SplitPhoto,
) -> Result<(), InboxCommandError> {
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

impl PostgresInbox {
    pub(crate) async fn finish_group_photo(
        &self,
        token: i64,
        group_photo: &GroupPhoto,
        outcome: QueueOutcome,
    ) -> Result<(), InboxCommandError> {
        if let QueueOutcome::DraftReady(_) | QueueOutcome::TagsSuggested(_) = outcome {
            return Err(InboxCommandError::Persist(
                "a group photo can only end with drafts".into(),
            ));
        }
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let found = match lock_group_photo(&mut tx, group_photo.tenant_id, group_photo.id).await {
            Err(InboxCommandError::NotFound) => false,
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
impl GroupPhotoCommandPort for PostgresInbox {
    async fn add_group_photo(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        location: Option<AssetId>,
    ) -> Result<GroupPhotoWithAuthor, InboxCommandError> {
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
        row.try_into().map_err(InboxCommandError::Persist)
    }

    async fn retry_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<(), InboxCommandError> {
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
    ) -> Result<(), InboxCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let photo_id = lock_group_photo(&mut tx, tenant_id, id).await?;
        delete_group_photo(&mut tx, id).await?;
        delete_unused_photo(&mut tx, photo_id).await?;
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl GroupPhotoQueryPort for PostgresInbox {
    async fn list_group_photos(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<GroupPhotoWithAuthor>, InboxQueryError> {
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
        .map_err(query_error)?;
        rows.into_iter()
            .map(|row| row.try_into().map_err(InboxQueryError::Infrastructure))
            .collect()
    }

    async fn get_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<Option<GroupPhotoWithAuthor>, InboxQueryError> {
        let row = fetch_group_photo(&self.pool, Some(tenant_id), id)
            .await
            .map_err(query_error)?;
        row.map(|row| row.try_into().map_err(InboxQueryError::Infrastructure))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use packrat_application::{
        DraftCommandPort, DraftQueryPort, EntryKind, PhotoQueryPort, QueuePort,
    };
    use sqlx::PgPool;

    use super::*;
    use crate::postgres_inbox_testing::*;

    fn whole(state: DraftState) -> QueueOutcome {
        QueueOutcome::GroupPhotoSplit(SplitPhoto::Whole(state))
    }

    #[sqlx::test]
    async fn an_added_group_photo_can_be_read_only_in_its_workspace(pool: PgPool) {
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
        assert_eq!(foreign, Err(InboxCommandError::NotFound));
        let found = home.drafts.get_group_photo(home.id, id).await;
        assert_eq!(found, Ok(Some(added.clone())));

        let refused = add(Some(spanner)).await;
        assert_eq!(refused, Err(InboxCommandError::LocationNotAContainer));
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

        assert!(matches!(split, Err(InboxCommandError::Persist(_))));
        assert_eq!(home.drafts.list_drafts(home.id).await, Ok(vec![]));
        let state = home.group_photo_state(original.id).await;
        assert_eq!(state, Some(GroupPhotoState::Processing));
        assert!(home.photo_exists(original.photo_id).await);
        assert_eq!(home.drafts.renew_claim(&claim).await, Ok(true));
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
        assert_eq!(foreign, Err(InboxCommandError::NotFound));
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
        assert_eq!(gone, Err(InboxCommandError::NotFound));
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
                    assert_eq!(error, InboxCommandError::NotFound);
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
}
