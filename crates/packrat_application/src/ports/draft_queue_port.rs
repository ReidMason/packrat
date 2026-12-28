use std::time::Duration;

use async_trait::async_trait;
use packrat_domain::draft::{Draft, DraftState};

use crate::ports::{DraftCommandError, SuggestedDetails};

/// How processing a draft ended.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum DraftOutcome {
    /// Ready for review, with any details that were suggested.
    Ready(Option<SuggestedDetails>),
    /// Failed for now, so the draft goes back in the queue after a delay.
    RetryAfter(Duration),
    /// Failed for the last time, until a person retries it.
    Failed,
    /// Stopped before there was a result, so the draft goes back in the queue. It does not count as
    /// an attempt.
    Interrupted,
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

impl DraftOutcome {
    /// What happens to a draft after `attempts` that all failed.
    pub fn after_failure(attempts: u32) -> Self {
        let failed_before = attempts.saturating_sub(1) as usize;
        RETRY_DELAYS
            .get(failed_before)
            .map_or(Self::Failed, |delay| Self::RetryAfter(*delay))
    }

    pub fn state(&self) -> DraftState {
        match self {
            Self::Ready(_) => DraftState::Ready,
            Self::Failed => DraftState::Failed,
            Self::RetryAfter(_) | Self::Interrupted => DraftState::Waiting,
        }
    }
}

/// A server's hold on the one draft being processed.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct DraftClaim {
    pub draft: Draft,
    /// Differs for every claim, even of the same draft.
    pub token: i64,
}

/// Hands out waiting drafts one at a time across every server that shares the database.
#[async_trait]
pub trait DraftQueuePort: Send + Sync {
    /// Marks the waiting draft that has been due longest as processing, counts the attempt and
    /// returns it. There is none to claim until the last claim is finished or taken over.
    async fn claim_next_draft(&self) -> Result<Option<DraftClaim>, DraftCommandError>;

    /// Shows that the claim's server is still alive. Returns false if the claim was lost.
    async fn renew_claim(&self, claim: &DraftClaim) -> Result<bool, DraftCommandError>;

    /// Takes over the current claim if it was not renewed for `silence`, so its draft can be
    /// finished. If that draft is gone, lets the next one be claimed instead.
    async fn take_over_claim(
        &self,
        silence: Duration,
    ) -> Result<Option<DraftClaim>, DraftCommandError>;

    /// Records the outcome, leaving alone what a person edited, and lets the next draft be
    /// claimed. The outcome is ignored if the draft is gone or the claim was lost.
    async fn finish_draft(
        &self,
        claim: &DraftClaim,
        outcome: DraftOutcome,
    ) -> Result<(), DraftCommandError>;
}
