//! Uploads batches of photos, one at a time so only one full-size photo is in memory.
use dioxus::html::FileData;
use dioxus::prelude::*;

use crate::api_client::{self, DraftDto};
use crate::photo;

#[derive(Clone, PartialEq)]
pub struct ChosenPhoto {
    pub file: FileData,
    pub tenant_id: i64,
    pub location_id: Option<i64>,
    /// Chosen by itself, so its draft opens once it is added.
    pub alone: bool,
}

#[derive(Clone, PartialEq)]
pub struct FailedPhoto {
    pub photo: ChosenPhoto,
    pub message: String,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// Photo uploads, which carry on while someone moves around the app.
#[derive(Clone, Copy)]
pub struct Uploads {
    pub progress: Signal<Option<Progress>>,
    /// How many photos the last batch added.
    pub added: Signal<usize>,
    pub failed: Signal<Vec<FailedPhoto>>,
    pub to_open: Signal<Option<DraftDto>>,
    /// Goes up when a batch ends, so the inbox knows to refresh.
    pub batches_ended: Signal<u32>,
}

impl Uploads {
    pub fn new() -> Self {
        Self {
            progress: Signal::new(None),
            added: Signal::new(0),
            failed: Signal::new(vec![]),
            to_open: Signal::new(None),
            batches_ended: Signal::new(0),
        }
    }

    pub fn retry_failed(mut self, api_base: Signal<String>, auth_token: Signal<Option<String>>) {
        if self.progress.peek().is_some() {
            return;
        }
        let failed = self.failed.take();
        self.start(
            failed.into_iter().map(|f| f.photo).collect(),
            api_base,
            auth_token,
        );
    }

    pub fn start(
        mut self,
        photos: Vec<ChosenPhoto>,
        api_base: Signal<String>,
        auth_token: Signal<Option<String>>,
    ) {
        if photos.is_empty() || self.progress.peek().is_some() {
            return;
        }
        let total = photos.len();
        let base = api_base.peek().clone();
        let token = auth_token.peek().clone();
        self.added.set(0);
        self.progress.set(Some(Progress { done: 0, total }));

        // Outlives the inbox, so opening a draft doesn't lose the rest of the batch.
        dioxus::core::spawn_forever(async move {
            for (index, photo) in photos.into_iter().enumerate() {
                let added = add(&base, &photo, token.as_deref()).await;
                if *auth_token.peek() != token {
                    self.failed.set(vec![]);
                    self.added.set(0);
                    break;
                }
                match added {
                    Ok(draft) => {
                        self.added += 1;
                        if photo.alone && total == 1 {
                            self.to_open.set(Some(draft));
                        }
                    }
                    Err(message) => self.failed.write().push(FailedPhoto { photo, message }),
                }
                self.progress.set(Some(Progress {
                    done: index + 1,
                    total,
                }));
            }
            self.progress.set(None);
            self.batches_ended += 1;
        });
    }
}

async fn add(base: &str, photo: &ChosenPhoto, token: Option<&str>) -> Result<DraftDto, String> {
    let shrunk = photo::shrink(&photo.file).await?;
    api_client::add_draft(base, photo.tenant_id, shrunk, photo.location_id, token).await
}
