//! Uploads batches of photos, one at a time so only one full-size photo is in memory.
use dioxus::html::FileData;
use dioxus::prelude::*;

use crate::api_client;
use crate::photo;

#[derive(Clone, PartialEq)]
pub struct ChosenPhoto {
    pub file: FileData,
    pub tenant_id: i64,
    pub location_id: Option<i64>,
    /// Shows several things, which should each become a draft.
    pub several_things: bool,
}

#[derive(Clone, PartialEq)]
pub struct FailedPhoto {
    pub photo: ChosenPhoto,
    pub message: String,
}

/// A location picked for the failed photos of one workspace.
#[derive(Clone, Copy, PartialEq)]
pub struct NewLocation {
    pub tenant_id: i64,
    pub location_id: Option<i64>,
}

impl NewLocation {
    fn replace(self, tenant_id: i64, location_id: Option<i64>) -> Option<i64> {
        if tenant_id == self.tenant_id {
            self.location_id
        } else {
            location_id
        }
    }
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
    /// Goes up when a batch ends, so the inbox knows to refresh.
    pub batches_ended: Signal<u32>,
}

impl Uploads {
    pub fn new() -> Self {
        Self {
            progress: Signal::new(None),
            added: Signal::new(0),
            failed: Signal::new(vec![]),
            batches_ended: Signal::new(0),
        }
    }

    pub fn would_lose_photos(self) -> bool {
        self.progress.peek().is_some() || !self.failed.peek().is_empty()
    }

    /// Drops what the next person to sign in should not see.
    pub fn forget(mut self) {
        self.failed.set(vec![]);
        self.added.set(0);
    }

    /// Tries again, in the location each photo was meant for unless another is given.
    pub fn retry_failed(
        mut self,
        location: Option<NewLocation>,
        api_base: Signal<String>,
        auth_token: Signal<Option<String>>,
    ) {
        if self.progress.peek().is_some() {
            return;
        }
        let failed = self.failed.take();
        let mut photos: Vec<_> = failed.into_iter().map(|f| f.photo).collect();
        if let Some(location) = location {
            for photo in &mut photos {
                photo.location_id = location.replace(photo.tenant_id, photo.location_id);
            }
        }
        self.start(photos, api_base, auth_token);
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

        // Outlives the page, so leaving it doesn't lose the rest of the batch.
        dioxus::core::spawn_forever(async move {
            for (index, photo) in photos.into_iter().enumerate() {
                let added = add(&base, &photo, token.as_deref()).await;
                if *auth_token.peek() != token {
                    self.forget();
                    break;
                }
                match added {
                    Ok(()) => self.added += 1,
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

async fn add(base: &str, photo: &ChosenPhoto, token: Option<&str>) -> Result<(), String> {
    let shrunk = photo::shrink(&photo.file).await?;
    api_client::add_photo(
        base,
        photo.tenant_id,
        shrunk,
        photo.location_id,
        photo.several_things,
        token,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_location_only_replaces_those_in_its_own_workspace() {
        let drawer = NewLocation {
            tenant_id: 1,
            location_id: Some(4),
        };
        let nowhere = NewLocation {
            tenant_id: 1,
            location_id: None,
        };

        assert_eq!(drawer.replace(1, Some(3)), Some(4));
        assert_eq!(drawer.replace(1, None), Some(4));
        assert_eq!(nowhere.replace(1, Some(3)), None);
        assert_eq!(drawer.replace(2, Some(3)), Some(3));
    }
}
