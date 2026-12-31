use std::time::Duration;

use async_trait::async_trait;
use packrat_application::{
    EntryKind, InboxCommandError, QueueClaim, QueueEntry, QueueOutcome, QueuePort,
};
use packrat_domain::tenant::TenantId;
use sqlx::PgConnection;

use crate::postgres_drafts::{find_draft, start_draft};
use crate::postgres_group_photos::{find_group_photo, start_group_photo};
use crate::postgres_inbox::{PostgresInbox, persist_error};
use crate::postgres_tag_reviews::{find_tag_review, start_tag_review};

fn parse_kind(kind: &str) -> Result<EntryKind, InboxCommandError> {
    EntryKind::parse(kind)
        .ok_or_else(|| InboxCommandError::Persist(format!("unknown queue entry kind {kind}")))
}

// `None` if another server holds the claim.
async fn hold_claim(
    conn: &mut PgConnection,
    kind: EntryKind,
    entry_id: i64,
) -> Result<Option<i64>, InboxCommandError> {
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

// False if the claim was already lost.
pub(crate) async fn release_claim(
    conn: &mut PgConnection,
    token: i64,
) -> Result<bool, InboxCommandError> {
    let released = sqlx::query!("DELETE FROM queue_claim WHERE token = $1", token)
        .execute(conn)
        .await
        .map_err(persist_error)?;
    Ok(released.rows_affected() > 0)
}

async fn find_entry(
    conn: &mut PgConnection,
    kind: EntryKind,
    id: i64,
) -> Result<Option<QueueEntry>, InboxCommandError> {
    Ok(match kind {
        EntryKind::Draft => find_draft(conn, id.into()).await?.map(QueueEntry::Draft),
        EntryKind::GroupPhoto => find_group_photo(conn, id.into())
            .await?
            .map(QueueEntry::GroupPhoto),
        EntryKind::TagReview => find_tag_review(conn, id.into())
            .await?
            .map(QueueEntry::TagReview),
    })
}

#[async_trait]
impl QueuePort for PostgresInbox {
    async fn claim_next(&self) -> Result<Option<QueueClaim>, InboxCommandError> {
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
               ), tag_review AS (
                   SELECT id, next_attempt FROM tag_reviews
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
                   UNION ALL
                   SELECT 'tag_review', id, next_attempt FROM tag_review
               ) due
               ORDER BY kind = 'tag_review', next_attempt, kind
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
        match kind {
            EntryKind::Draft => start_draft(&mut tx, next.id.into()).await?,
            EntryKind::GroupPhoto => start_group_photo(&mut tx, next.id.into()).await?,
            EntryKind::TagReview => start_tag_review(&mut tx, next.id.into()).await?,
        }
        let entry = find_entry(&mut tx, kind, next.id)
            .await?
            .ok_or(InboxCommandError::NotFound)?;
        tx.commit().await.map_err(persist_error)?;
        Ok(Some(QueueClaim { entry, token }))
    }

    async fn renew_claim(&self, claim: &QueueClaim) -> Result<bool, InboxCommandError> {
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
    ) -> Result<Option<QueueClaim>, InboxCommandError> {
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
        let entry = find_entry(&mut tx, parse_kind(&taken.kind)?, taken.entry_id).await?;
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
    ) -> Result<(), InboxCommandError> {
        match &claim.entry {
            QueueEntry::Draft(draft) => self.finish_draft(claim.token, draft, outcome).await,
            QueueEntry::GroupPhoto(photo) => {
                self.finish_group_photo(claim.token, photo, outcome).await
            }
            QueueEntry::TagReview(review) => {
                self.finish_tag_review(claim.token, review, outcome).await
            }
        }
    }

    async fn retry_failed(&self, tenant_id: TenantId) -> Result<(), InboxCommandError> {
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

#[cfg(test)]
mod tests {
    use packrat_application::{
        AssetCommandError, AssetCommandPort, DraftApproval, DraftCommandPort, DraftQueryPort,
        GroupPhotoCommandPort, TagCommandPort,
    };
    use packrat_domain::asset::AssetId;
    use packrat_domain::draft::{DraftDetails, DraftEdits, DraftState, ModelProblem};
    use packrat_domain::partial_asset::PartialAsset;
    use packrat_domain::tag::TagName;
    use sqlx::PgPool;

    use super::*;
    use crate::postgres::run_migrations;
    use crate::postgres_inbox_testing::*;
    use crate::postgres_tags::PostgresTags;

    fn improve(location: AssetId) -> PartialAsset {
        PartialAsset {
            parent: Some(Some(location)),
            add_tags: vec![TagName::from("Tool"), TagName::from("Metal")],
            ..Default::default()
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
                EntryKind::TagReview => panic!("no tag reviews were started"),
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
                assert!(!matches!(error, InboxCommandError::Persist(_)), "{error}");
            }
            for error in [unmarked.err(), deleted.err(), improved.err()]
                .into_iter()
                .flatten()
            {
                assert!(!matches!(error, AssetCommandError::Persist(_)), "{error}");
            }
            assert!(home.photo_exists(first.photo_id).await);
            for result in [shelf_retried, shelf_discarded] {
                assert!(matches!(result, Ok(()) | Err(InboxCommandError::NotFound)));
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
        assert_eq!(foreign, Err(InboxCommandError::NotFound));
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
        let other_server = PostgresInbox::new(pool);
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
        let other_server = PostgresInbox::new(pool);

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
    async fn drafts_and_group_photos_share_one_claim_and_the_longest_due_goes_first(pool: PgPool) {
        use EntryKind::{Draft, GroupPhoto};
        let home = Home::new(pool).await;
        for kind in [Draft, GroupPhoto, GroupPhoto, Draft] {
            if kind == Draft {
                home.waiting().await;
            } else {
                home.group_photo().await;
            }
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
    async fn every_failed_draft_and_group_photo_in_one_workspace_is_retried_together(pool: PgPool) {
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
