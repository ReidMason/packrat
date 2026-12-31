use std::time::Duration;

use async_trait::async_trait;
use packrat_domain::draft::{Draft, DraftState, ModelProblem};
use packrat_domain::group_photo::{GroupPhoto, GroupPhotoState};
use packrat_domain::photo::Photo;
use packrat_domain::tag::TagName;
use packrat_domain::tag_review::{TagReview, TagReviewState};
use packrat_domain::tenant::TenantId;

use crate::ports::{InboxCommandError, SuggestedDetails};

/// How processing a queue entry ended.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum QueueOutcome {
    /// The draft is ready for review, with any details that were suggested.
    DraftReady(Option<SuggestedDetails>),
    /// Drafts take the place of the group photo.
    GroupPhotoSplit(SplitPhoto),
    /// The tag review is ready, or is dropped if there are no tags.
    TagsSuggested(Vec<TagName>),
    Failed(FailedAttempt),
    /// The model could not be used at all, so the entry keeps its place in the queue. It does not
    /// count as an attempt.
    Postponed(ModelProblem),
    /// Stopped before there was a result, so the entry goes back in the queue. It does not count as
    /// an attempt.
    Interrupted,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum SplitPhoto {
    /// A photo of each thing, which all become waiting drafts.
    Things(Vec<Photo>),
    /// The whole photo becomes one draft in this state.
    Whole(DraftState),
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub struct FailedAttempt {
    /// When the entry goes back in the queue, or `None` once only a person can retry it.
    pub retry_after: Option<Duration>,
}

const MINUTE: Duration = Duration::from_secs(60);

/// Early retries cover a brief outage. Later ones spread out enough to outlast one of a few hours.
const RETRY_DELAYS: [Duration; 5] = [
    MINUTE,
    MINUTE.saturating_mul(5),
    MINUTE.saturating_mul(15),
    MINUTE.saturating_mul(60),
    MINUTE.saturating_mul(240),
];

impl FailedAttempt {
    /// What happens to an entry after `attempts` that all failed.
    pub fn after(attempts: u32) -> Self {
        let failed_before = attempts.saturating_sub(1) as usize;
        Self {
            retry_after: RETRY_DELAYS.get(failed_before).copied(),
        }
    }
}

impl QueueOutcome {
    pub fn draft_state(&self) -> DraftState {
        match self {
            Self::DraftReady(_) => DraftState::Ready,
            _ if self.gave_up() => DraftState::Failed,
            _ => DraftState::Waiting,
        }
    }

    /// The state of a group photo that this outcome leaves in the inbox.
    pub fn group_photo_state(&self) -> GroupPhotoState {
        if self.gave_up() {
            GroupPhotoState::Failed
        } else {
            GroupPhotoState::Waiting
        }
    }

    pub fn tag_review_state(&self) -> TagReviewState {
        match self {
            Self::TagsSuggested(_) => TagReviewState::Ready,
            _ if self.gave_up() => TagReviewState::Failed,
            _ => TagReviewState::Waiting,
        }
    }

    fn gave_up(&self) -> bool {
        matches!(self, Self::Failed(failure) if failure.retry_after.is_none())
    }

    pub fn counts_as_attempt(&self) -> bool {
        !matches!(self, Self::Postponed(_) | Self::Interrupted)
    }

    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Failed(failure) => failure.retry_after,
            _ => None,
        }
    }

    /// The problem to show with the entry from now on, given the one it had `before`.
    pub fn model_problem(&self, before: Option<ModelProblem>) -> Option<ModelProblem> {
        match self {
            Self::Postponed(problem) => Some(*problem),
            Self::Interrupted => before,
            Self::DraftReady(_)
            | Self::GroupPhotoSplit(_)
            | Self::TagsSuggested(_)
            | Self::Failed(_) => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum EntryKind {
    Draft,
    GroupPhoto,
    TagReview,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::GroupPhoto => "group_photo",
            Self::TagReview => "tag_review",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Draft, Self::GroupPhoto, Self::TagReview]
            .into_iter()
            .find(|kind| kind.as_str() == value)
    }
}

/// Something the background worker processes.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum QueueEntry {
    Draft(Draft),
    GroupPhoto(GroupPhoto),
    TagReview(TagReview),
}

impl QueueEntry {
    pub fn kind(&self) -> EntryKind {
        match self {
            Self::Draft(_) => EntryKind::Draft,
            Self::GroupPhoto(_) => EntryKind::GroupPhoto,
            Self::TagReview(_) => EntryKind::TagReview,
        }
    }

    /// Unique only among entries of the same kind.
    pub fn id(&self) -> i64 {
        match self {
            Self::Draft(draft) => draft.id.into(),
            Self::GroupPhoto(photo) => photo.id.into(),
            Self::TagReview(review) => review.id.into(),
        }
    }

    /// How often processing was attempted, including any attempt under way.
    pub fn attempts(&self) -> u32 {
        match self {
            Self::Draft(draft) => draft.attempts,
            Self::GroupPhoto(photo) => photo.attempts,
            Self::TagReview(review) => review.attempts,
        }
    }
}

/// A server's hold on the one entry being processed.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct QueueClaim {
    pub entry: QueueEntry,
    /// Differs for every claim, even of the same entry.
    pub token: i64,
}

/// Hands out waiting entries one at a time across every server that shares the database.
#[async_trait]
pub trait QueuePort: Send + Sync {
    /// Marks the waiting entry that has been due longest as processing, counts the attempt and
    /// returns it. Tag reviews go last, as there can be one for every asset. There is none to claim until the last claim is finished or taken over.
    async fn claim_next(&self) -> Result<Option<QueueClaim>, InboxCommandError>;

    /// Shows that the claim's server is still alive. Returns false if the claim was lost.
    async fn renew_claim(&self, claim: &QueueClaim) -> Result<bool, InboxCommandError>;

    /// Takes over the current claim if it was not renewed for `silence`, so its entry can be
    /// finished. If that entry is gone, lets the next one be claimed instead.
    async fn take_over_claim(
        &self,
        silence: Duration,
    ) -> Result<Option<QueueClaim>, InboxCommandError>;

    /// Records the outcome, leaving alone what a person edited, and lets the next entry be
    /// claimed. The outcome is ignored if the entry is gone or the claim was lost.
    async fn finish(
        &self,
        claim: &QueueClaim,
        outcome: QueueOutcome,
    ) -> Result<(), InboxCommandError>;

    /// Puts every failed draft and group photo in the workspace back in the queue with all its attempts.
    async fn retry_failed(&self, tenant_id: TenantId) -> Result<(), InboxCommandError>;
}
