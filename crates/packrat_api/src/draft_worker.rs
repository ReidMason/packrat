use std::sync::Arc;
use std::time::Duration;

use packrat_application::{
    DetailSuggestionPort, DraftCommandError, DraftOutcome, DraftQueryPort, DraftQueuePort,
    PhotoQueryPort, TagQueryPort, suggest_for_draft,
};
use packrat_domain::draft::Draft;
use tokio::sync::watch;

use crate::state::AppState;

const CHECK_QUEUE_EVERY: Duration = Duration::from_secs(1);
const RETRY_DATABASE_AFTER: Duration = Duration::from_secs(5);

/// Fills in waiting drafts in the background, one at a time.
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
                Ok(true) => continue,
                Ok(false) => CHECK_QUEUE_EVERY,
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

    /// Processes the oldest waiting draft, or puts it back in the queue if `stop` becomes true.
    /// Returns whether there was one.
    pub async fn process_next(
        &self,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<bool, DraftCommandError> {
        let Some(draft) = self.queue.claim_next_draft().await? else {
            return Ok(false);
        };
        let outcome = tokio::select! {
            biased;
            () = stopped(stop) => DraftOutcome::Interrupted,
            outcome = self.suggest(&draft) => outcome,
        };
        // Giving up here would leave the draft claimed, which blocks every other one.
        while let Err(err) = self.queue.finish_draft(&draft, outcome.clone()).await {
            tracing::error!(draft = i64::from(draft.id), error = %err, "could not save a draft's result");
            tokio::select! {
                biased;
                () = stopped(stop) => return Err(err),
                () = tokio::time::sleep(RETRY_DATABASE_AFTER) => {}
            }
        }
        Ok(true)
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
                tracing::warn!(draft = i64::from(draft.id), error = %err, "could not fill in a draft");
                DraftOutcome::Failed
            }
        }
    }
}

/// Also ends if the sender is gone, as nothing could stop the worker after that.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}
