//! What the tests of the inbox adapters share.
use std::time::Duration;

use packrat_application::{
    AssetQueryPort, DraftCommandPort, DraftQueryPort, EntryKind, FailedAttempt,
    GroupPhotoCommandPort, GroupPhotoQueryPort, PhotoQueryPort, QueueClaim, QueueEntry,
    QueueOutcome, QueuePort, SplitPhoto, SuggestedDetails,
};
use packrat_domain::asset::{AssetId, AssetName};
use packrat_domain::draft::{Draft, DraftDetails, DraftEdits, DraftId, DraftState};
use packrat_domain::group_photo::{GroupPhoto, GroupPhotoId, GroupPhotoState};
use packrat_domain::partial_asset::PartialAsset;
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;
use sqlx::PgPool;

use crate::postgres::{PostgresAssetCommand, PostgresAssetQuery};
use crate::postgres_inbox::PostgresInbox;

pub async fn insert_user(pool: &PgPool, email: &str) -> UserId {
    sqlx::query_scalar!(
        "INSERT INTO users (email, password_hash) VALUES ($1, 'x') RETURNING id",
        email,
    )
    .fetch_one(pool)
    .await
    .unwrap()
    .into()
}

pub async fn insert_asset(pool: &PgPool, tenant_id: TenantId, is_container: bool) -> AssetId {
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

pub async fn insert_tenant(pool: &PgPool) -> TenantId {
    sqlx::query_scalar!("INSERT INTO tenants (name) VALUES ('Home') RETURNING id")
        .fetch_one(pool)
        .await
        .unwrap()
        .into()
}

pub fn photo(subject: &str) -> Photo {
    Photo::parse([b"\xFF\xD8\xFF", subject.as_bytes()].concat()).unwrap()
}

pub async fn share_photo(pool: &PgPool, draft: &Draft) -> DraftId {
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

pub struct Home {
    pub pool: PgPool,
    pub drafts: PostgresInbox,
    pub assets: PostgresAssetCommand,
    pub ada: UserId,
    pub id: TenantId,
}

impl Home {
    pub async fn new(pool: PgPool) -> Self {
        Self {
            ada: insert_user(&pool, "ada@example.com").await,
            id: insert_tenant(&pool).await,
            drafts: PostgresInbox::new(pool.clone()),
            assets: PostgresAssetCommand::new(pool.clone()),
            pool,
        }
    }

    pub async fn draft(&self, edits: DraftEdits) -> Draft {
        self.draft_in(DraftState::Ready, edits).await
    }

    pub async fn waiting(&self) -> Draft {
        self.draft_in(DraftState::Waiting, DraftEdits::default())
            .await
    }

    pub async fn group_photo(&self) -> GroupPhoto {
        self.drafts
            .add_group_photo(self.id, self.ada, photo("shelf"), None)
            .await
            .unwrap()
            .group_photo
    }

    pub async fn group_photo_state(&self, id: GroupPhotoId) -> Option<GroupPhotoState> {
        let found = self.drafts.get_group_photo(self.id, id).await.unwrap();
        found.map(|found| found.group_photo.state)
    }

    pub async fn claim(&self) -> Option<QueueClaim> {
        self.drafts.claim_next().await.unwrap()
    }

    pub async fn finish(&self, claim: &QueueClaim, outcome: QueueOutcome) {
        let finished = self.drafts.finish(claim, outcome).await;
        assert_eq!(finished, Ok(()));
    }

    /// Moves everything stored about the queue into the past, instead of waiting.
    pub async fn time_passes(&self, time: Duration) {
        for table in [
            "drafts SET next_attempt = next_attempt",
            "group_photos SET next_attempt = next_attempt",
            "tag_reviews SET next_attempt = next_attempt",
            "queue_claim SET renewed = renewed",
        ] {
            sqlx::query(&format!("UPDATE {table} - make_interval(secs => $1)"))
                .bind(time.as_secs_f64())
                .execute(&self.pool)
                .await
                .unwrap();
        }
    }

    pub async fn state(&self, id: DraftId) -> Option<DraftState> {
        let found = self.drafts.get_draft(self.id, id).await.unwrap();
        found.map(|found| found.draft.state)
    }

    pub async fn draft_in(&self, state: DraftState, edits: DraftEdits) -> Draft {
        let mut details = DraftDetails::default();
        details.edit(edits);
        self.drafts
            .add_draft(self.id, self.ada, photo("spanner"), details, state)
            .await
            .unwrap()
            .draft
    }

    pub async fn details(&self, id: DraftId) -> Option<DraftDetails> {
        let found = self.drafts.get_draft(self.id, id).await.unwrap();
        found.map(|found| found.draft.details)
    }

    pub async fn asset_names(&self) -> Vec<String> {
        let query = PostgresAssetQuery::new(self.pool.clone());
        let listed = query.list_active_assets(self.id).await.unwrap();
        listed.into_iter().map(|a| a.asset.name.into()).collect()
    }

    pub async fn photo_exists(&self, id: PhotoId) -> bool {
        let found = self.drafts.get_photo(self.id, id).await.unwrap();
        found.is_some()
    }
}

pub fn named(name: &str) -> DraftEdits {
    DraftEdits {
        name: Some(AssetName::parse(name)),
        ..Default::default()
    }
}

pub fn tagged(names: &[&str]) -> DraftEdits {
    DraftEdits {
        tags: Some(names.iter().copied().map(TagName::from).collect()),
        ..Default::default()
    }
}

pub fn in_container(name: &str, location: AssetId) -> DraftEdits {
    DraftEdits {
        location: Some(Some(location)),
        ..named(name)
    }
}

pub fn unmark() -> PartialAsset {
    PartialAsset {
        is_container: Some(false),
        ..Default::default()
    }
}

pub fn retry_after(delay: Duration) -> QueueOutcome {
    QueueOutcome::Failed(FailedAttempt {
        retry_after: Some(delay),
    })
}

pub fn given_up() -> QueueOutcome {
    QueueOutcome::Failed(FailedAttempt { retry_after: None })
}

pub fn toolbox() -> QueueOutcome {
    let suggested = SuggestedDetails::new("Toolbox", "Red", &["Storage"], true);
    QueueOutcome::DraftReady(Some(suggested))
}

pub const MINUTE: Duration = Duration::from_secs(60);

pub fn claimed_draft(claim: &QueueClaim) -> &Draft {
    match &claim.entry {
        QueueEntry::Draft(draft) => draft,
        entry => panic!("claimed {entry:?}"),
    }
}

pub fn claimed_id(claim: Option<QueueClaim>) -> Option<DraftId> {
    claim.map(|claim| claimed_draft(&claim).id)
}

pub fn things(names: &[&str]) -> QueueOutcome {
    let photos = names.iter().map(|name| photo(name)).collect();
    QueueOutcome::GroupPhotoSplit(SplitPhoto::Things(photos))
}

pub async fn claimed_kinds(home: &Home, times: usize) -> Vec<EntryKind> {
    let mut kinds = Vec::new();
    for _ in 0..times {
        let claim = home.claim().await.unwrap();
        kinds.push(claim.entry.kind());
        home.finish(&claim, given_up()).await;
    }
    kinds
}

pub async fn migrate_up_to(pool: &PgPool, excluded: i64) {
    let mut before = sqlx::migrate!("./migrations");
    before.migrations.to_mut().retain(|m| m.version < excluded);
    before.run(pool).await.unwrap();
}
