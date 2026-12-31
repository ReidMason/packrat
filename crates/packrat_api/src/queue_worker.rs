use std::sync::Arc;
use std::time::Duration;

use packrat_application::{
    AssetQueryPort, DetailSuggestionPort, DraftQueryPort, FailedAttempt, InboxCommandError,
    PhotoEditorPort, PhotoQueryPort, QueueClaim, QueueEntry, QueueOutcome, QueuePort,
    SplitGroupPhotoError, SplitPhoto, SuggestForAssetError, TagQueryPort, split_group_photo,
    suggest_for_asset, suggest_for_draft,
};
use packrat_domain::draft::{Draft, DraftState};
use packrat_domain::group_photo::GroupPhoto;
use packrat_domain::tag_review::TagReview;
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
    /// The model can't be used, so there is no point in trying the next entry yet.
    ModelDown,
}

/// Processes waiting queue entries in the background, one at a time.
#[derive(Clone)]
pub struct QueueWorker {
    queue: Arc<dyn QueuePort>,
    assets: Arc<dyn AssetQueryPort>,
    drafts: Arc<dyn DraftQueryPort>,
    photos: Arc<dyn PhotoQueryPort>,
    photo_editor: Arc<dyn PhotoEditorPort>,
    tags: Arc<dyn TagQueryPort>,
    model: Option<Arc<dyn DetailSuggestionPort>>,
}

impl QueueWorker {
    pub fn new(state: &AppState) -> Self {
        Self {
            queue: state.queue.clone(),
            assets: state.query.clone(),
            drafts: state.draft_query.clone(),
            photos: state.photo_query.clone(),
            photo_editor: state.photo_editor.clone(),
            tags: state.tag_query.clone(),
            model: state.model.clone(),
        }
    }

    /// Processes entries until `stop` becomes true.
    pub async fn run(self, mut stop: watch::Receiver<bool>) {
        while !*stop.borrow() {
            let pause = match self.process_next(&mut stop).await {
                Ok(Progress::Processed) => continue,
                Ok(Progress::NothingWaiting) => CHECK_QUEUE_EVERY,
                Ok(Progress::ModelDown) => CHECK_MODEL_EVERY,
                Err(err) => {
                    tracing::error!(error = %err, "could not check the queue");
                    RETRY_DATABASE_AFTER
                }
            };
            tokio::select! {
                () = stopped(&mut stop) => {}
                () = tokio::time::sleep(pause) => {}
            }
        }
    }

    /// Processes the next waiting entry, or puts it back in the queue if `stop` becomes true. First
    /// deals with an entry whose server disappeared.
    pub async fn process_next(
        &self,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<Progress, InboxCommandError> {
        if let Some(abandoned) = self.queue.take_over_claim(ABANDONED_AFTER).await? {
            let entry = &abandoned.entry;
            let outcome = QueueOutcome::Failed(FailedAttempt::after(entry.attempts()));
            tracing::warn!(
                kind = entry.kind().as_str(),
                id = entry.id(),
                attempt = entry.attempts(),
                next = ?outcome,
                "a server disappeared while processing a queue entry"
            );
            self.finish(&abandoned, outcome, stop).await?;
            return Ok(Progress::Processed);
        }
        let Some(claim) = self.queue.claim_next().await? else {
            return Ok(Progress::NothingWaiting);
        };
        let outcome = tokio::select! {
            biased;
            () = stopped(stop) => QueueOutcome::Interrupted,
            () = self.lost(&claim) => {
                tracing::warn!(
                    kind = claim.entry.kind().as_str(),
                    id = claim.entry.id(),
                    "another server took over a queue entry, so its result is dropped"
                );
                return Ok(Progress::Processed);
            }
            outcome = self.process_apart(&claim.entry) => outcome,
        };
        let progress = match outcome {
            QueueOutcome::Postponed(_) => Progress::ModelDown,
            _ => Progress::Processed,
        };
        self.finish(&claim, outcome, stop).await?;
        Ok(progress)
    }

    /// Keeps renewing the claim, and ends only once it is lost.
    async fn lost(&self, claim: &QueueClaim) {
        loop {
            tokio::time::sleep(RENEW_CLAIM_EVERY).await;
            match self.queue.renew_claim(claim).await {
                Ok(true) => {}
                Ok(false) => return,
                Err(err) => {
                    tracing::error!(error = %err, "could not renew the claim on a queue entry");
                }
            }
        }
    }

    /// Runs in its own task, so a panic is one more failure instead of the end of the worker.
    async fn process_apart(&self, entry: &QueueEntry) -> QueueOutcome {
        let mut task = JoinSet::new();
        let (worker, own_entry) = (self.clone(), entry.clone());
        task.spawn(async move { worker.process(&own_entry).await });
        match task.join_next().await {
            Some(Ok(outcome)) => outcome,
            _ => {
                tracing::error!(
                    kind = entry.kind().as_str(),
                    id = entry.id(),
                    "processing a queue entry panicked"
                );
                QueueOutcome::Failed(FailedAttempt::after(entry.attempts()))
            }
        }
    }

    async fn process(&self, entry: &QueueEntry) -> QueueOutcome {
        match entry {
            QueueEntry::Draft(draft) => self.suggest(draft).await,
            QueueEntry::GroupPhoto(photo) => self.split(photo).await,
            QueueEntry::TagReview(review) => self.suggest_tags(review).await,
        }
    }

    /// Saves the outcome, however long the database is down. A result that is refused while the
    /// database is up counts as a failure, as it would hold up every other entry.
    async fn finish(
        &self,
        claim: &QueueClaim,
        mut outcome: QueueOutcome,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<(), InboxCommandError> {
        let mut refused = 0;
        while let Err(err) = self.queue.finish(claim, outcome.clone()).await {
            tracing::error!(
                kind = claim.entry.kind().as_str(),
                id = claim.entry.id(),
                error = %err,
                "could not save the result for a queue entry"
            );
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
                outcome = QueueOutcome::Failed(FailedAttempt::after(claim.entry.attempts()));
            }
        }
        Ok(())
    }

    async fn suggest(&self, draft: &Draft) -> QueueOutcome {
        let Some(model) = &self.model else {
            return QueueOutcome::DraftReady(None);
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
            Ok(details) => QueueOutcome::DraftReady(details),
            Err(err) => {
                let outcome = match err.model_problem() {
                    Some(problem) => QueueOutcome::Postponed(problem),
                    None => QueueOutcome::Failed(FailedAttempt::after(draft.attempts)),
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

    async fn split(&self, photo: &GroupPhoto) -> QueueOutcome {
        let whole = |state| QueueOutcome::GroupPhotoSplit(SplitPhoto::Whole(state));
        let Some(model) = &self.model else {
            return whole(DraftState::Ready);
        };
        let split = split_group_photo(
            model.as_ref(),
            self.photos.as_ref(),
            self.photo_editor.as_ref(),
            photo,
        )
        .await;
        match split {
            Ok(things) if things.is_empty() => whole(DraftState::Waiting),
            Ok(things) => QueueOutcome::GroupPhotoSplit(SplitPhoto::Things(things)),
            Err(err) => {
                let outcome = match (&err, err.model_problem()) {
                    (_, Some(problem)) => QueueOutcome::Postponed(problem),
                    // Another attempt would end the same way.
                    (SplitGroupPhotoError::Edit(_), _) => whole(DraftState::Waiting),
                    _ => QueueOutcome::Failed(FailedAttempt::after(photo.attempts)),
                };
                tracing::warn!(
                    group_photo = i64::from(photo.id),
                    attempt = photo.attempts,
                    error = %err,
                    next = ?outcome,
                    "could not split a group photo"
                );
                outcome
            }
        }
    }

    async fn suggest_tags(&self, review: &TagReview) -> QueueOutcome {
        let Some(model) = &self.model else {
            return QueueOutcome::TagsSuggested(Vec::new());
        };
        let suggested = suggest_for_asset(
            model.as_ref(),
            self.assets.as_ref(),
            self.photos.as_ref(),
            self.tags.as_ref(),
            self.drafts.as_ref(),
            review.tenant_id,
            review.asset_id,
        )
        .await;
        match suggested {
            Ok(improvements) => QueueOutcome::TagsSuggested(improvements.new_tags),
            Err(SuggestForAssetError::NotFound) => QueueOutcome::TagsSuggested(Vec::new()),
            Err(err) => {
                let outcome = match (&err, err.model_problem()) {
                    (_, Some(problem)) => QueueOutcome::Postponed(problem),
                    // Another attempt would end the same way.
                    (SuggestForAssetError::Text(_), _) => {
                        QueueOutcome::Failed(FailedAttempt { retry_after: None })
                    }
                    _ => QueueOutcome::Failed(FailedAttempt::after(review.attempts)),
                };
                tracing::warn!(
                    asset = i64::from(review.asset_id),
                    attempt = review.attempts,
                    error = %err,
                    next = ?outcome,
                    "could not suggest tags for an asset"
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
