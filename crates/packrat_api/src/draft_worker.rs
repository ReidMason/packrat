use std::sync::Arc;
use std::time::Duration;

use packrat_application::{
    DetailSuggestionPort, DraftClaim, DraftCommandError, DraftFailure, DraftOutcome,
    DraftQueryPort, DraftQueuePort, PhotoQueryPort, TagQueryPort, suggest_for_draft,
};
use packrat_domain::draft::Draft;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::state::AppState;

const CHECK_QUEUE_EVERY: Duration = Duration::from_secs(1);
const CHECK_MODEL_EVERY: Duration = Duration::from_secs(30);
const RETRY_DATABASE_AFTER: Duration = Duration::from_secs(5);
const RENEW_CLAIM_EVERY: Duration = Duration::from_secs(10);
/// Allows for several failed renewals. The model's timeout does not matter here.
const ABANDONED_AFTER: Duration = Duration::from_secs(60);
const MAX_REFUSED_SAVES: u32 = 3;

/// What the worker found to do.
#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum Progress {
    NothingWaiting,
    Processed,
    /// The model can't be used, so there is no point in trying the next draft yet.
    ModelDown,
}

/// Fills in waiting drafts in the background, one at a time.
#[derive(Clone)]
pub struct DraftWorker {
    queue: Arc<dyn DraftQueuePort>,
    drafts: Arc<dyn DraftQueryPort>,
    photos: Arc<dyn PhotoQueryPort>,
    tags: Arc<dyn TagQueryPort>,
    model: Option<Arc<dyn DetailSuggestionPort>>,
}

impl DraftWorker {
    pub fn new(state: &AppState) -> Self {
        Self {
            queue: state.draft_queue.clone(),
            drafts: state.draft_query.clone(),
            photos: state.photo_query.clone(),
            tags: state.tag_query.clone(),
            model: state.model.clone(),
        }
    }

    /// Processes drafts until `stop` becomes true.
    pub async fn run(self, mut stop: watch::Receiver<bool>) {
        while !*stop.borrow() {
            let pause = match self.process_next(&mut stop).await {
                Ok(Progress::Processed) => continue,
                Ok(Progress::NothingWaiting) => CHECK_QUEUE_EVERY,
                Ok(Progress::ModelDown) => CHECK_MODEL_EVERY,
                Err(err) => {
                    tracing::error!(error = %err, "could not check for waiting drafts");
                    RETRY_DATABASE_AFTER
                }
            };
            tokio::select! {
                () = stopped(&mut stop) => {}
                () = tokio::time::sleep(pause) => {}
            }
        }
    }

    /// Processes the next waiting draft, or puts it back in the queue if `stop` becomes true. First
    /// deals with a draft whose server disappeared.
    pub async fn process_next(
        &self,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<Progress, DraftCommandError> {
        if let Some(abandoned) = self.queue.take_over_claim(ABANDONED_AFTER).await? {
            let draft = &abandoned.draft;
            let outcome = DraftOutcome::Failed(DraftFailure::after(draft.attempts));
            tracing::warn!(
                draft = i64::from(draft.id),
                attempt = draft.attempts,
                next = ?outcome,
                "a server disappeared while filling in a draft"
            );
            self.finish(&abandoned, outcome, stop).await?;
            return Ok(Progress::Processed);
        }
        let Some(claim) = self.queue.claim_next_draft().await? else {
            return Ok(Progress::NothingWaiting);
        };
        let outcome = tokio::select! {
            biased;
            () = stopped(stop) => DraftOutcome::Interrupted,
            () = self.lost(&claim) => {
                tracing::warn!(
                    draft = i64::from(claim.draft.id),
                    "another server took over a draft, so its result is dropped"
                );
                return Ok(Progress::Processed);
            }
            outcome = self.suggest_apart(&claim.draft) => outcome,
        };
        let progress = match outcome {
            DraftOutcome::Postponed(_) => Progress::ModelDown,
            _ => Progress::Processed,
        };
        self.finish(&claim, outcome, stop).await?;
        Ok(progress)
    }

    /// Keeps renewing the claim, and ends only once it is lost.
    async fn lost(&self, claim: &DraftClaim) {
        loop {
            tokio::time::sleep(RENEW_CLAIM_EVERY).await;
            match self.queue.renew_claim(claim).await {
                Ok(true) => {}
                Ok(false) => return,
                Err(err) => {
                    tracing::error!(error = %err, "could not renew the claim on a draft");
                }
            }
        }
    }

    /// Runs in its own task, so a panic is one more failure instead of the end of the worker.
    async fn suggest_apart(&self, draft: &Draft) -> DraftOutcome {
        let mut task = JoinSet::new();
        let (worker, own_draft) = (self.clone(), draft.clone());
        task.spawn(async move { worker.suggest(&own_draft).await });
        match task.join_next().await {
            Some(Ok(outcome)) => outcome,
            _ => {
                tracing::error!(draft = i64::from(draft.id), "filling in a draft panicked");
                DraftOutcome::Failed(DraftFailure::after(draft.attempts))
            }
        }
    }

    /// Saves the outcome, however long the database is down. A result that is refused while the
    /// database is up counts as a failure, as it would hold up every other draft.
    async fn finish(
        &self,
        claim: &DraftClaim,
        mut outcome: DraftOutcome,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<(), DraftCommandError> {
        let mut refused = 0;
        while let Err(err) = self.queue.finish_draft(claim, outcome.clone()).await {
            tracing::error!(draft = i64::from(claim.draft.id), error = %err, "could not save a draft's result");
            tokio::select! {
                biased;
                () = stopped(stop) => return Err(err),
                () = tokio::time::sleep(RETRY_DATABASE_AFTER) => {}
            }
            match self.queue.renew_claim(claim).await {
                Ok(true) => refused += 1,
                Ok(false) => return Ok(()),
                Err(_) => {}
            }
            if refused == MAX_REFUSED_SAVES {
                outcome = DraftOutcome::Failed(DraftFailure::after(claim.draft.attempts));
            }
        }
        Ok(())
    }

    async fn suggest(&self, draft: &Draft) -> DraftOutcome {
        let Some(model) = &self.model else {
            return DraftOutcome::Ready(None);
        };
        let suggested = suggest_for_draft(
            model.as_ref(),
            self.tags.as_ref(),
            self.drafts.as_ref(),
            self.photos.as_ref(),
            draft,
        )
        .await;
        match suggested {
            Ok(details) => DraftOutcome::Ready(details),
            Err(err) => {
                let outcome = match err.model_problem() {
                    Some(problem) => DraftOutcome::Postponed(problem),
                    None => DraftOutcome::Failed(DraftFailure::after(draft.attempts)),
                };
                tracing::warn!(
                    draft = i64::from(draft.id),
                    attempt = draft.attempts,
                    error = %err,
                    next = ?outcome,
                    "could not fill in a draft"
                );
                outcome
            }
        }
    }
}

/// Also ends if the sender is gone, as nothing could stop the worker after that.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}
