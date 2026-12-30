use async_trait::async_trait;
use packrat_application::{
    InboxCommandError, InboxQueryError, QueueOutcome, TagReviewCommandPort, TagReviewQueryPort,
};
use packrat_domain::asset::AssetId;
use packrat_domain::draft::ModelProblem;
use packrat_domain::tag::TagName;
use packrat_domain::tag_review::{TagReview, TagReviewId, TagReviewState};
use packrat_domain::tenant::TenantId;
use sqlx::PgConnection;

use crate::postgres_inbox::{PostgresInbox, persist_error, query_error};
use crate::postgres_queue::release_claim;
use crate::postgres_tags::add_asset_tags;

struct TagReviewRow {
    id: i64,
    tenant_id: i64,
    asset_id: i64,
    state: String,
    attempts: i32,
    model_problem: Option<String>,
    tags: Vec<String>,
}

impl TryFrom<TagReviewRow> for TagReview {
    type Error = String;

    fn try_from(row: TagReviewRow) -> Result<Self, String> {
        let state = TagReviewState::parse(&row.state)
            .ok_or_else(|| format!("unknown tag review state {}", row.state))?;
        let model_problem = row
            .model_problem
            .map(|p| ModelProblem::parse(&p).ok_or_else(|| format!("unknown model problem {p}")))
            .transpose()?;
        Ok(Self {
            id: TagReviewId::from(row.id),
            tenant_id: TenantId::from(row.tenant_id),
            asset_id: AssetId::from(row.asset_id),
            state,
            attempts: row.attempts.unsigned_abs(),
            model_problem,
            tags: row.tags.into_iter().map(TagName::from).collect(),
        })
    }
}

pub(crate) async fn find_tag_review(
    conn: &mut PgConnection,
    id: TagReviewId,
) -> Result<Option<TagReview>, InboxCommandError> {
    let row = sqlx::query_as!(
        TagReviewRow,
        "SELECT id, tenant_id, asset_id, state, attempts, model_problem, tags
         FROM tag_reviews WHERE id = $1",
        i64::from(id),
    )
    .fetch_optional(conn)
    .await
    .map_err(persist_error)?;
    row.map(TagReview::try_from)
        .transpose()
        .map_err(InboxCommandError::Persist)
}

pub(crate) async fn start_tag_review(
    conn: &mut PgConnection,
    id: TagReviewId,
) -> Result<(), InboxCommandError> {
    sqlx::query!(
        "UPDATE tag_reviews SET state = 'processing', attempts = attempts + 1 WHERE id = $1",
        i64::from(id),
    )
    .execute(conn)
    .await
    .map(|_| ())
    .map_err(persist_error)
}

impl PostgresInbox {
    pub(crate) async fn finish_tag_review(
        &self,
        token: i64,
        review: &TagReview,
        outcome: QueueOutcome,
    ) -> Result<(), InboxCommandError> {
        if let QueueOutcome::DraftReady(_) | QueueOutcome::GroupPhotoSplit(_) = outcome {
            return Err(InboxCommandError::Persist(
                "a tag review can only end with tags".into(),
            ));
        }
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        // Before the claim, in the order that claiming locks them.
        sqlx::query!(
            "SELECT id FROM tag_reviews WHERE id = $1 FOR UPDATE",
            i64::from(review.id),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(persist_error)?;
        if !release_claim(&mut tx, token).await? {
            return Ok(());
        }
        let state = outcome.tag_review_state();
        let not_counted = i32::from(!outcome.counts_as_attempt());
        let retry_after = outcome.retry_after().map(|delay| delay.as_secs_f64());
        let model_problem = outcome.model_problem(review.model_problem);
        let tags: Vec<String> = match outcome {
            QueueOutcome::TagsSuggested(tags) => tags.into_iter().map(String::from).collect(),
            _ => Vec::new(),
        };
        if state == TagReviewState::Ready && tags.is_empty() {
            sqlx::query!(
                "DELETE FROM tag_reviews WHERE id = $1",
                i64::from(review.id),
            )
            .execute(&mut *tx)
            .await
            .map_err(persist_error)?;
        } else {
            sqlx::query!(
                "UPDATE tag_reviews
                 SET state = $1, attempts = attempts - $2,
                     next_attempt = COALESCE(NOW() + make_interval(secs => $3), next_attempt),
                     model_problem = $4, tags = $5
                 WHERE id = $6",
                state.as_str(),
                not_counted,
                retry_after,
                model_problem.map(ModelProblem::as_str),
                &tags,
                i64::from(review.id),
            )
            .execute(&mut *tx)
            .await
            .map_err(persist_error)?;
        }
        tx.commit().await.map_err(persist_error)
    }
}

#[async_trait]
impl TagReviewCommandPort for PostgresInbox {
    // This and `stop_tag_reviews` lock reviews in the order of their assets, so they can't deadlock.
    async fn start_tag_reviews(&self, tenant_id: TenantId) -> Result<(), InboxCommandError> {
        sqlx::query!(
            "INSERT INTO tag_reviews (tenant_id, asset_id)
             SELECT tenant_id, id FROM assets
             WHERE tenant_id = $1 AND deleted IS NULL
             ORDER BY id
             ON CONFLICT (asset_id) DO UPDATE
             SET state = 'waiting', attempts = 0, next_attempt = NOW(), model_problem = NULL
             WHERE tag_reviews.state = 'failed'",
            i64::from(tenant_id),
        )
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(persist_error)
    }

    async fn stop_tag_reviews(&self, tenant_id: TenantId) -> Result<(), InboxCommandError> {
        sqlx::query!(
            "DELETE FROM tag_reviews
             WHERE id IN (
                 SELECT id FROM tag_reviews
                 WHERE tenant_id = $1 AND state <> 'ready'
                 ORDER BY asset_id
                 FOR UPDATE
             )",
            i64::from(tenant_id),
        )
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(persist_error)
    }

    async fn accept_tag_review(
        &self,
        tenant_id: TenantId,
        id: TagReviewId,
        tags: Vec<TagName>,
    ) -> Result<(), InboxCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        // Every change to an asset's tags locks the asset first, so they can't mix or deadlock.
        let asset_id = sqlx::query_scalar!(
            "SELECT a.id FROM assets a
             INNER JOIN tag_reviews r ON r.asset_id = a.id
             WHERE r.id = $1 AND r.tenant_id = $2 AND a.deleted IS NULL
             FOR NO KEY UPDATE OF a",
            i64::from(id),
            i64::from(tenant_id),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(persist_error)?
        .ok_or(InboxCommandError::NotFound)?;
        let accepted = sqlx::query!(
            "DELETE FROM tag_reviews WHERE id = $1 AND state = 'ready'",
            i64::from(id),
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;
        if accepted.rows_affected() == 0 {
            return Err(InboxCommandError::NotFound);
        }
        add_asset_tags(&mut tx, tenant_id, asset_id, &tags)
            .await
            .map_err(persist_error)?;
        tx.commit().await.map_err(persist_error)
    }

    async fn dismiss_tag_review(
        &self,
        tenant_id: TenantId,
        id: TagReviewId,
    ) -> Result<(), InboxCommandError> {
        let dismissed = sqlx::query!(
            "DELETE FROM tag_reviews WHERE id = $1 AND tenant_id = $2",
            i64::from(id),
            i64::from(tenant_id),
        )
        .execute(&self.pool)
        .await
        .map_err(persist_error)?;
        if dismissed.rows_affected() == 0 {
            return Err(InboxCommandError::NotFound);
        }
        Ok(())
    }
}

#[async_trait]
impl TagReviewQueryPort for PostgresInbox {
    async fn list_tag_reviews(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<TagReview>, InboxQueryError> {
        let rows = sqlx::query_as!(
            TagReviewRow,
            "SELECT id, tenant_id, asset_id, state, attempts, model_problem, tags
             FROM tag_reviews WHERE tenant_id = $1 ORDER BY id",
            i64::from(tenant_id),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(query_error)?;
        rows.into_iter()
            .map(|row| row.try_into().map_err(InboxQueryError::Infrastructure))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use packrat_application::{
        AssetCommandPort, AssetQueryPort, EntryKind, QueueClaim, QueueEntry, QueuePort,
    };
    use sqlx::PgPool;

    use super::*;
    use crate::postgres::PostgresAssetQuery;
    use crate::postgres_inbox_testing::*;

    fn suggested(names: &[&str]) -> QueueOutcome {
        QueueOutcome::TagsSuggested(names.iter().copied().map(TagName::from).collect())
    }

    fn claimed_review(claim: &QueueClaim) -> &TagReview {
        match &claim.entry {
            QueueEntry::TagReview(review) => review,
            entry => panic!("claimed {entry:?}"),
        }
    }

    impl Home {
        async fn reviews(&self) -> Vec<TagReview> {
            self.drafts.list_tag_reviews(self.id).await.unwrap()
        }

        async fn start(&self) {
            self.drafts.start_tag_reviews(self.id).await.unwrap();
        }

        async fn ready_review(&self, names: &[&str]) -> TagReview {
            self.start().await;
            let claim = self.claim().await.unwrap();
            self.finish(&claim, suggested(names)).await;
            let id = claimed_review(&claim).id;
            let mut reviews = self.reviews().await.into_iter();
            reviews.find(|review| review.id == id).unwrap()
        }

        async fn tags_of(&self, id: AssetId) -> Vec<String> {
            let query = PostgresAssetQuery::new(self.pool.clone());
            let found = query.get_asset_by_id(self.id, id).await.unwrap().unwrap();
            found.tags.into_iter().map(|tag| tag.name.into()).collect()
        }
    }

    #[sqlx::test]
    async fn starting_queues_each_active_asset_once(pool: PgPool) {
        let home = Home::new(pool).await;
        let elsewhere = insert_tenant(&home.pool).await;
        insert_asset(&home.pool, elsewhere, false).await;
        let drill = insert_asset(&home.pool, home.id, false).await;
        let gone = insert_asset(&home.pool, home.id, false).await;
        home.assets.delete_asset(home.id, gone).await.unwrap();

        home.start().await;
        home.start().await;

        let reviews = home.reviews().await;
        let queued: Vec<_> = reviews.iter().map(|r| (r.asset_id, r.state)).collect();
        assert_eq!(queued, [(drill, TagReviewState::Waiting)]);
    }

    #[sqlx::test]
    async fn starting_again_retries_failed_reviews_and_keeps_ready_ones(pool: PgPool) {
        let home = Home::new(pool).await;
        insert_asset(&home.pool, home.id, false).await;
        insert_asset(&home.pool, home.id, false).await;
        let ready = home.ready_review(&["Tool"]).await;
        let claim = home.claim().await.unwrap();
        home.finish(&claim, given_up()).await;
        let failed = home.reviews().await.pop().unwrap();
        assert_eq!((failed.state, failed.attempts), (TagReviewState::Failed, 1));

        home.start().await;

        let reviews = home.reviews().await;
        assert_eq!(reviews[0], ready);
        assert_eq!(ready.tags, [TagName::from("Tool")]);
        let retried = &reviews[1];
        assert_eq!(
            (retried.id, retried.state, retried.attempts),
            (failed.id, TagReviewState::Waiting, 0)
        );
    }

    #[sqlx::test]
    async fn the_inbox_goes_before_tag_reviews(pool: PgPool) {
        use EntryKind::{Draft, GroupPhoto, TagReview};
        let home = Home::new(pool).await;
        insert_asset(&home.pool, home.id, false).await;
        home.start().await;
        home.group_photo().await;
        home.waiting().await;

        assert_eq!(
            claimed_kinds(&home, 3).await,
            [GroupPhoto, Draft, TagReview]
        );
        assert_eq!(home.claim().await, None);
    }

    #[sqlx::test]
    async fn a_review_is_tried_again_later_and_a_postponed_one_keeps_its_attempts(pool: PgPool) {
        let home = Home::new(pool).await;
        insert_asset(&home.pool, home.id, false).await;
        home.start().await;
        let claim = home.claim().await.unwrap();
        home.finish(&claim, QueueOutcome::Postponed(ModelProblem::Refused))
            .await;
        let review = home.reviews().await.remove(0);
        assert_eq!(review.attempts, 0);
        assert_eq!(review.model_problem, Some(ModelProblem::Refused));

        let claim = home.claim().await.unwrap();
        home.finish(&claim, retry_after(MINUTE)).await;
        let review = home.reviews().await.remove(0);
        assert!(review.is_retrying());
        assert_eq!(review.model_problem, None);
        assert_eq!(home.claim().await, None);
        home.time_passes(MINUTE).await;
        assert_eq!(claimed_review(&home.claim().await.unwrap()).attempts, 2);
    }

    #[sqlx::test]
    async fn a_review_without_tags_is_dropped(pool: PgPool) {
        let home = Home::new(pool).await;
        insert_asset(&home.pool, home.id, false).await;
        home.start().await;
        let claim = home.claim().await.unwrap();

        home.finish(&claim, suggested(&[])).await;

        assert_eq!(home.reviews().await, []);
        assert_eq!(home.claim().await, None);
    }

    #[sqlx::test]
    async fn stopping_keeps_only_what_is_ready_even_from_the_model(pool: PgPool) {
        let home = Home::new(pool).await;
        for _ in 0..3 {
            insert_asset(&home.pool, home.id, false).await;
        }
        let ready = home.ready_review(&["Tool"]).await;
        let claim = home.claim().await.unwrap();

        home.drafts.stop_tag_reviews(home.id).await.unwrap();
        home.finish(&claim, suggested(&["Late"])).await;

        assert_eq!(home.reviews().await, [ready]);
        assert_eq!(home.claim().await, None);
        home.waiting().await;
        assert!(home.claim().await.is_some());
    }

    #[sqlx::test]
    async fn accepting_adds_tags_and_keeps_the_others(pool: PgPool) {
        let home = Home::new(pool).await;
        let drill = insert_asset(&home.pool, home.id, false).await;
        let mut conn = home.pool.acquire().await.unwrap();
        add_asset_tags(&mut conn, home.id, drill.into(), &[TagName::from("Tool")])
            .await
            .unwrap();
        let review = home.ready_review(&["Electric", "Metal"]).await;
        let elsewhere = insert_tenant(&home.pool).await;
        let accept = async |tenant_id| {
            let tags = vec![TagName::from("Electric"), TagName::from("tool")];
            let accepted = home.drafts.accept_tag_review(tenant_id, review.id, tags);
            accepted.await
        };

        assert_eq!(accept(elsewhere).await, Err(InboxCommandError::NotFound));
        assert_eq!(accept(home.id).await, Ok(()));

        assert_eq!(home.tags_of(drill).await, ["Electric", "Tool"]);
        assert_eq!(home.reviews().await, []);
        assert_eq!(accept(home.id).await, Err(InboxCommandError::NotFound));
    }

    #[sqlx::test]
    async fn an_unfinished_review_or_deleted_asset_cannot_be_accepted(pool: PgPool) {
        let home = Home::new(pool).await;
        let drill = insert_asset(&home.pool, home.id, false).await;
        home.start().await;
        let id = home.reviews().await[0].id;
        let accept = async || {
            let tags = vec![TagName::from("Tool")];
            home.drafts.accept_tag_review(home.id, id, tags).await
        };
        assert_eq!(accept().await, Err(InboxCommandError::NotFound));

        let claim = home.claim().await.unwrap();
        home.finish(&claim, suggested(&["Tool"])).await;
        home.assets.delete_asset(home.id, drill).await.unwrap();

        assert_eq!(accept().await, Err(InboxCommandError::NotFound));
    }

    #[sqlx::test]
    async fn dismissing_leaves_the_asset_alone(pool: PgPool) {
        let home = Home::new(pool).await;
        let drill = insert_asset(&home.pool, home.id, false).await;
        let review = home.ready_review(&["Tool"]).await;
        let elsewhere = insert_tenant(&home.pool).await;
        let dismiss = async |tenant_id| home.drafts.dismiss_tag_review(tenant_id, review.id).await;

        assert_eq!(dismiss(elsewhere).await, Err(InboxCommandError::NotFound));
        assert_eq!(dismiss(home.id).await, Ok(()));

        assert_eq!(home.reviews().await, []);
        assert!(home.tags_of(drill).await.is_empty());
    }

    #[sqlx::test]
    async fn a_review_can_be_taken_over_after_a_crash(pool: PgPool) {
        let home = Home::new(pool).await;
        insert_asset(&home.pool, home.id, false).await;
        home.start().await;
        let lost = home.claim().await.unwrap();
        home.time_passes(MINUTE).await;

        let taken = home.drafts.take_over_claim(MINUTE).await.unwrap().unwrap();
        home.finish(&lost, suggested(&["Lost"])).await;
        home.finish(&taken, suggested(&["Kept"])).await;

        assert_eq!(home.reviews().await[0].tags, [TagName::from("Kept")]);
    }

    #[sqlx::test]
    async fn everything_about_reviews_at_once_never_deadlocks(pool: PgPool) {
        let home = Home::new(pool).await;
        for _ in 0..20 {
            insert_asset(&home.pool, home.id, false).await;
        }
        for _ in 0..20 {
            let first = home.ready_review(&["Tool", "Metal"]).await;
            let second = home.ready_review(&["Metal", "Tool"]).await;
            let claim = home.claim().await.unwrap();
            let accept = |review: &TagReview| {
                home.drafts
                    .accept_tag_review(home.id, review.id, review.tags.clone())
            };

            let (accepted, also_accepted, started, stopped, finished, claimed) = tokio::join!(
                accept(&first),
                accept(&second),
                home.drafts.start_tag_reviews(home.id),
                home.drafts.stop_tag_reviews(home.id),
                home.drafts.finish(&claim, suggested(&["Tool"])),
                home.drafts.claim_next(),
            );

            assert_eq!((accepted, also_accepted), (Ok(()), Ok(())));
            assert_eq!((started, stopped, finished), (Ok(()), Ok(()), Ok(())));
            if let Some(claim) = claimed.unwrap() {
                home.finish(&claim, given_up()).await;
            }
            sqlx::query("DELETE FROM tag_reviews")
                .execute(&home.pool)
                .await
                .unwrap();
        }
    }
}
