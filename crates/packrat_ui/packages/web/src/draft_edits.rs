//! Saves edits to drafts as they are made, and keeps any the server has not stored yet.
use std::collections::HashMap;
use std::future::poll_fn;
use std::task::{Poll, Waker};

use dioxus::prelude::*;

use crate::api_client::{self, DraftChanges, DraftDto, DraftError};

impl DraftChanges {
    /// These changes followed by `newer` ones.
    pub fn then(self, newer: Self) -> Self {
        Self {
            name: newer.name.or(self.name),
            description: newer.description.or(self.description),
            tags: newer.tags.or(self.tags),
            location_id: newer.location_id.or(self.location_id),
            is_container: newer.is_container.or(self.is_container),
        }
    }
}

impl DraftDto {
    pub fn with(mut self, changes: DraftChanges) -> Self {
        if let Some(name) = changes.name {
            self.name = Some(name);
        }
        if let Some(description) = changes.description {
            self.description = Some(description);
        }
        if let Some(tags) = changes.tags {
            self.tags = tags;
        }
        if let Some(location_id) = changes.location_id {
            self.location_id = location_id;
        }
        if let Some(is_container) = changes.is_container {
            self.is_container = is_container;
        }
        self
    }
}

/// Where and as whom a draft's edits are saved.
#[derive(Clone, PartialEq)]
pub struct SaveTo {
    pub api_base: String,
    pub token: Option<String>,
    pub tenant_id: i64,
    pub draft_id: i64,
}

struct Unsaved {
    to: SaveTo,
    changes: DraftChanges,
    saving: bool,
    error: Option<DraftError>,
}

impl Unsaved {
    fn already_handled(&self) -> bool {
        matches!(self.error, Some(DraftError::AlreadyHandled(_)))
    }
}

#[derive(Clone, PartialEq)]
pub enum SaveState {
    Saved,
    Saving,
    Failed(DraftError),
}

/// Edits to drafts that are still being saved, or could not be. Outlives the draft page, so
/// leaving it loses nothing.
#[derive(Clone, Copy)]
pub struct DraftEdits {
    unsaved: Signal<HashMap<i64, Unsaved>>,
    waiting: Signal<Vec<Waker>>,
}

impl DraftEdits {
    pub fn new() -> Self {
        Self {
            unsaved: Signal::new(HashMap::new()),
            waiting: Signal::new(vec![]),
        }
    }

    /// Saves the changes at once, or as soon as the save under way for this draft ends.
    pub fn save(mut self, to: SaveTo, changes: DraftChanges) {
        let id = to.draft_id;
        {
            let mut unsaved = self.unsaved.write();
            let entry = unsaved.entry(id).or_insert_with(|| Unsaved {
                to: to.clone(),
                changes: DraftChanges::default(),
                saving: false,
                error: None,
            });
            if entry.already_handled() {
                return;
            }
            entry.to = to;
            entry.changes = std::mem::take(&mut entry.changes).then(changes);
        }
        self.start(id);
    }

    /// Tries again to save what failed.
    pub fn retry(self, draft_id: i64) {
        if self.unsaved.peek().contains_key(&draft_id) {
            self.start(draft_id);
        }
    }

    pub fn state(self, draft_id: i64) -> SaveState {
        match self.unsaved.read().get(&draft_id) {
            None => SaveState::Saved,
            Some(Unsaved {
                saving: false,
                error: Some(error),
                ..
            }) => SaveState::Failed(error.clone()),
            Some(_) => SaveState::Saving,
        }
    }

    /// Changes to a draft that the server refused or never received.
    pub fn unsaved(self, draft_id: i64) -> DraftChanges {
        let unsaved = self.unsaved.peek();
        unsaved
            .get(&draft_id)
            .map(|entry| entry.changes.clone())
            .unwrap_or_default()
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn would_lose_edits(self) -> bool {
        let unsaved = self.unsaved.peek();
        unsaved
            .values()
            .any(|entry| entry.saving || entry.changes != DraftChanges::default())
    }

    /// Waits until nothing is being saved.
    pub async fn settled(mut self) {
        poll_fn(|cx| {
            if self.unsaved.peek().values().any(|entry| entry.saving) {
                self.waiting.write().push(cx.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await
    }

    /// Waits until every edit to the draft is stored, trying failed ones once more.
    pub async fn finish(self, draft_id: i64) -> Result<(), DraftError> {
        self.retry(draft_id);
        self.settled().await;
        let unsaved = self.unsaved.peek();
        match unsaved.get(&draft_id).and_then(|entry| entry.error.clone()) {
            None => Ok(()),
            Some(error) => Err(error),
        }
    }

    /// Records that someone else approved or discarded the draft, so it takes no more edits.
    pub fn already_handled(mut self, to: SaveTo, message: String) {
        self.unsaved.write().insert(
            to.draft_id,
            Unsaved {
                to,
                changes: DraftChanges::default(),
                saving: false,
                error: Some(DraftError::AlreadyHandled(message)),
            },
        );
    }

    /// Drops any edits to a draft that has been discarded.
    pub fn abandon(mut self, draft_id: i64) {
        self.unsaved.write().remove(&draft_id);
    }

    /// Drops edits that could not be saved for someone who has signed out.
    pub fn forget(mut self, token: &str) {
        self.unsaved
            .write()
            .retain(|_, entry| entry.to.token.as_deref() != Some(token));
    }

    fn start(mut self, id: i64) {
        {
            let mut unsaved = self.unsaved.write();
            let Some(entry) = unsaved.get_mut(&id) else {
                return;
            };
            if entry.saving || entry.already_handled() {
                return;
            }
            entry.saving = true;
            entry.error = None;
        }
        dioxus::core::spawn_forever(async move {
            while let Some((to, changes)) = self.take(id) {
                let saved = api_client::edit_draft(
                    &to.api_base,
                    to.tenant_id,
                    to.draft_id,
                    &changes,
                    to.token.as_deref(),
                )
                .await;
                if let Err(error) = saved {
                    self.fail(id, changes, error);
                    break;
                }
            }
            let waiting = self.waiting.take();
            waiting.into_iter().for_each(Waker::wake);
        });
    }

    /// The next changes to send. With none left, the draft is saved and forgotten here.
    fn take(&mut self, id: i64) -> Option<(SaveTo, DraftChanges)> {
        let mut unsaved = self.unsaved.write();
        let entry = unsaved.get_mut(&id)?;
        let changes = std::mem::take(&mut entry.changes);
        if changes == DraftChanges::default() {
            unsaved.remove(&id);
            return None;
        }
        Some((entry.to.clone(), changes))
    }

    fn fail(&mut self, id: i64, sent: DraftChanges, error: DraftError) {
        let mut unsaved = self.unsaved.write();
        let Some(entry) = unsaved.get_mut(&id) else {
            return;
        };
        entry.saving = false;
        entry.changes = match &error {
            DraftError::AlreadyHandled(_) => DraftChanges::default(),
            DraftError::Other(_) => sent.then(std::mem::take(&mut entry.changes)),
        };
        entry.error = Some(error);
    }
}

/// Has the browser ask before closing or reloading the tab while edits are unsaved.
#[cfg(target_arch = "wasm32")]
pub fn warn_before_losing(edits: DraftEdits) {
    use wasm_bindgen::prelude::*;

    let Some(window) = web_sys::window() else {
        return;
    };
    let ask = Closure::<dyn Fn(web_sys::Event)>::new(move |event: web_sys::Event| {
        if edits.would_lose_edits() {
            event.prevent_default();
        }
    });
    let _ = window.add_event_listener_with_callback("beforeunload", ask.as_ref().unchecked_ref());
    ask.forget();
}

#[cfg(not(target_arch = "wasm32"))]
pub fn warn_before_losing(_edits: DraftEdits) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_changes_win_field_by_field_even_when_they_clear_one() {
        let older = DraftChanges {
            name: Some("Spanner".into()),
            location_id: Some(Some(4)),
            tags: Some(vec!["Tool".into()]),
            ..Default::default()
        };
        let newer = DraftChanges {
            name: Some(String::new()),
            location_id: Some(None),
            ..Default::default()
        };

        assert_eq!(
            older.then(newer),
            DraftChanges {
                name: Some(String::new()),
                location_id: Some(None),
                tags: Some(vec!["Tool".into()]),
                ..Default::default()
            }
        );
    }
}
