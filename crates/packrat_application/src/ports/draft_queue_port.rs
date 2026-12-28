use async_trait::async_trait;
use packrat_domain::draft::{Draft, DraftState};

use crate::ports::{DraftCommandError, SuggestedDetails};

/// How processing a draft ended.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum DraftOutcome {
    /// Ready for review, with any details that were suggested.
    Ready(Option<SuggestedDetails>),
    Failed,
    /// Stopped before there was a result, so the draft goes back in the queue.
    Interrupted,
}

impl DraftOutcome {
    pub fn state(&self) -> DraftState {
        match self {
            Self::Ready(_) => DraftState::Ready,
            Self::Failed => DraftState::Failed,
            Self::Interrupted => DraftState::Waiting,
        }
    }
}

/// Hands out waiting drafts one at a time across every server that shares the database.
#[async_trait]
pub trait DraftQueuePort: Send + Sync {
    /// Marks the oldest waiting draft as processing and returns it. There is none to claim until
    /// the last one claimed is finished.
    async fn claim_next_draft(&self) -> Result<Option<Draft>, DraftCommandError>;

    /// Records the outcome, leaving alone what a person edited, and lets the next draft be
    /// claimed. The outcome is ignored if the draft is gone or is no longer claimed.
    async fn finish_draft(
        &self,
        draft: &Draft,
        outcome: DraftOutcome,
    ) -> Result<(), DraftCommandError>;
}
