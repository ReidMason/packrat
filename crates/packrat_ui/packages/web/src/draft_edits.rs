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

const LOCATION_FIELD: &str = "location";

impl DraftDto {
    /// Whether a person chose its location, or chose to have none.
    pub fn has_chosen_location(&self) -> bool {
        self.edited_fields.iter().any(|f| f == LOCATION_FIELD)
    }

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
            if !self.has_chosen_location() {
                self.edited_fields.push(LOCATION_FIELD.into());
            }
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

/// A run of revisions made here, with nobody else's in between.
struct OwnRevisions {
    first: i64,
    last: i64,
    changes: DraftChanges,
}

/// The edits made here to one draft.
struct LocalEdits {
    to: SaveTo,
    stored: Vec<OwnRevisions>,
    /// Everything typed so far, as the server trims what it stores.
    typed: DraftChanges,
    sending: DraftChanges,
    pending: DraftChanges,
    saving: bool,
    error: Option<DraftError>,
}

impl LocalEdits {
    fn new(to: SaveTo) -> Self {
        Self {
            to,
            stored: vec![],
            typed: DraftChanges::default(),
            sending: DraftChanges::default(),
            pending: DraftChanges::default(),
            saving: false,
            error: None,
        }
    }

    fn already_handled(&self) -> bool {
        matches!(self.error, Some(DraftError::AlreadyHandled(_)))
    }

    fn is_unsaved(&self) -> bool {
        self.saving || self.pending != DraftChanges::default()
    }

    fn add(&mut self, changes: DraftChanges) {
        self.typed = std::mem::take(&mut self.typed).then(changes.clone());
        self.pending = std::mem::take(&mut self.pending).then(changes);
    }

    /// The next changes to send, or `None` once all are stored.
    fn take(&mut self) -> Option<DraftChanges> {
        self.sending = std::mem::take(&mut self.pending);
        self.saving = self.sending != DraftChanges::default();
        self.saving.then(|| self.sending.clone())
    }

    fn stored_as(&mut self, revision: i64) {
        let changes = std::mem::take(&mut self.sending);
        match self.stored.last_mut() {
            Some(run) if run.last + 1 == revision => {
                run.last = revision;
                run.changes = std::mem::take(&mut run.changes).then(changes);
            }
            _ => self.stored.push(OwnRevisions {
                first: revision,
                last: revision,
                changes,
            }),
        }
    }

    fn failed(&mut self, error: DraftError) {
        self.saving = false;
        let sent = std::mem::take(&mut self.sending);
        let pending = std::mem::take(&mut self.pending);
        if let DraftError::Other(_) = error {
            self.pending = sent.then(pending);
        }
        self.error = Some(error);
    }

    /// The draft with the edits it does not include yet.
    fn over(&self, draft: DraftDto) -> DraftDto {
        let revision = draft.revision;
        let mut shown = self
            .stored
            .iter()
            .filter(|run| run.last > revision)
            .fold(draft, |draft, run| draft.with(run.changes.clone()))
            .with(self.sending.clone())
            .with(self.pending.clone());
        keep_spaces(&mut shown.name, &self.typed.name);
        keep_spaces(&mut shown.description, &self.typed.description);
        shown
    }

    /// The newest revision that differs from the one shown only by edits made here.
    fn seen(&self, shown: i64) -> i64 {
        self.stored.iter().fold(shown, |seen, run| {
            if run.first <= seen + 1 {
                seen.max(run.last)
            } else {
                seen
            }
        })
    }
}

/// Without this, a reload would take away the space someone just typed.
fn keep_spaces(shown: &mut Option<String>, typed: &Option<String>) {
    let stored = shown.as_deref().unwrap_or_default().trim();
    if typed.as_deref().is_some_and(|typed| typed.trim() == stored) {
        shown.clone_from(typed);
    }
}

#[derive(Clone, PartialEq)]
pub enum SaveState {
    Saved,
    Saving,
    Failed(DraftError),
}

/// Edits made here to drafts. Outlives the draft page, so leaving it loses nothing.
#[derive(Clone, Copy)]
pub struct DraftEdits {
    local: Signal<HashMap<i64, LocalEdits>>,
    waiting: Signal<Vec<Waker>>,
}

impl DraftEdits {
    pub fn new() -> Self {
        Self {
            local: Signal::new(HashMap::new()),
            waiting: Signal::new(vec![]),
        }
    }

    /// Saves the changes at once, or as soon as the save under way for this draft ends.
    pub fn save(mut self, to: SaveTo, changes: DraftChanges) {
        let id = to.draft_id;
        {
            let mut local = self.local.write();
            let edits = local
                .entry(id)
                .or_insert_with(|| LocalEdits::new(to.clone()));
            if edits.already_handled() {
                return;
            }
            edits.to = to;
            edits.add(changes);
        }
        self.start(id);
    }

    #[cfg(test)]
    pub fn add_unsaved(mut self, to: SaveTo, changes: DraftChanges) {
        let mut edits = LocalEdits::new(to);
        edits.add(changes);
        self.local.write().insert(edits.to.draft_id, edits);
    }

    /// Tries again to save what failed.
    pub fn retry(self, draft_id: i64) {
        self.start(draft_id);
    }

    pub fn state(self, draft_id: i64) -> SaveState {
        match self.local.read().get(&draft_id) {
            Some(edits) if edits.saving => SaveState::Saving,
            Some(LocalEdits {
                error: Some(error), ..
            }) => SaveState::Failed(error.clone()),
            _ => SaveState::Saved,
        }
    }

    /// The draft with the edits made here that it does not include yet.
    pub fn over(self, draft: DraftDto) -> DraftDto {
        match self.local.read().get(&draft.id) {
            Some(edits) => edits.over(draft),
            None => draft,
        }
    }

    /// The revision someone has seen if they were shown this one and have made the edits here.
    pub fn seen(self, draft_id: i64, shown: i64) -> i64 {
        let local = self.local.peek();
        local.get(&draft_id).map_or(shown, |e| e.seen(shown))
    }

    pub fn would_lose_edits(self) -> bool {
        self.local.peek().values().any(LocalEdits::is_unsaved)
    }

    pub fn any_unsaved(self) -> bool {
        self.local.read().values().any(LocalEdits::is_unsaved)
    }

    /// Waits until nothing is being saved.
    pub async fn settled(mut self) {
        poll_fn(|cx| {
            if self.local.peek().values().any(|edits| edits.saving) {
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
        let local = self.local.peek();
        match local.get(&draft_id).and_then(|edits| edits.error.clone()) {
            None => Ok(()),
            Some(error) => Err(error),
        }
    }

    /// Records that someone else approved or discarded the draft, so it takes no more edits.
    pub fn already_handled(mut self, to: SaveTo, message: String) {
        let id = to.draft_id;
        let mut edits = LocalEdits::new(to);
        edits.error = Some(DraftError::AlreadyHandled(message));
        self.local.write().insert(id, edits);
    }

    /// Drops the edits to a draft that has been approved or discarded.
    pub fn abandon(mut self, draft_id: i64) {
        self.local.write().remove(&draft_id);
    }

    /// Drops the edits of someone who has signed out.
    pub fn forget(mut self, token: &str) {
        self.local
            .write()
            .retain(|_, edits| edits.to.token.as_deref() != Some(token));
    }

    fn start(mut self, id: i64) {
        {
            let mut local = self.local.write();
            let Some(edits) = local.get_mut(&id) else {
                return;
            };
            let nothing_to_save = edits.pending == DraftChanges::default();
            if edits.saving || nothing_to_save || edits.already_handled() {
                return;
            }
            edits.saving = true;
            edits.error = None;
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
                let mut local = self.local.write();
                let Some(edits) = local.get_mut(&id) else {
                    break;
                };
                match saved {
                    Ok(revision) => edits.stored_as(revision),
                    Err(error) => {
                        edits.failed(error);
                        break;
                    }
                }
            }
            let waiting = self.waiting.take();
            waiting.into_iter().for_each(Waker::wake);
        });
    }

    fn take(&mut self, id: i64) -> Option<(SaveTo, DraftChanges)> {
        let mut local = self.local.write();
        let edits = local.get_mut(&id)?;
        let changes = edits.take()?;
        Some((edits.to.clone(), changes))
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

    fn named(name: &str) -> DraftChanges {
        DraftChanges {
            name: Some(name.into()),
            ..Default::default()
        }
    }

    fn tagged(tag: &str) -> DraftChanges {
        DraftChanges {
            tags: Some(vec![tag.into()]),
            ..Default::default()
        }
    }

    fn edits() -> LocalEdits {
        LocalEdits::new(SaveTo {
            api_base: String::new(),
            token: None,
            tenant_id: 1,
            draft_id: 1,
        })
    }

    fn store(edits: &mut LocalEdits, changes: DraftChanges, revision: i64) {
        edits.add(changes);
        edits.take().unwrap();
        edits.stored_as(revision);
    }

    fn draft(revision: i64, name: &str) -> DraftDto {
        DraftDto {
            name: Some(name.into()),
            revision,
            ..crate::review::sample_draft(1)
        }
    }

    #[test]
    fn own_edits_count_as_seen_until_someone_elses_come_between() {
        let mut edits = edits();
        assert_eq!(edits.seen(4), 4);

        store(&mut edits, named("Spanner"), 5);
        store(&mut edits, named("Wrench"), 6);
        assert_eq!(edits.seen(4), 6);
        assert_eq!(edits.seen(5), 6, "a reload can overtake a save");
        assert_eq!(edits.seen(3), 3);

        store(&mut edits, tagged("Tool"), 8);
        assert_eq!(edits.seen(4), 6, "someone else made revision 7");
        assert_eq!(edits.seen(7), 8);
        assert_eq!(edits.seen(9), 9);
    }

    #[test]
    fn edits_show_until_the_draft_includes_them() {
        let mut edits = edits();
        store(&mut edits, named("Spanner"), 2);
        edits.add(tagged("Tool"));

        let shown = edits.over(draft(1, "Suggested"));
        assert_eq!(shown.name.as_deref(), Some("Spanner"));
        assert_eq!(shown.tags, ["Tool"]);

        let renamed_since = edits.over(draft(3, "Wrench"));
        assert_eq!(renamed_since.name.as_deref(), Some("Wrench"));
        assert_eq!(renamed_since.tags, ["Tool"]);
    }

    #[test]
    fn a_failed_save_is_kept_for_the_next_try() {
        let mut edits = edits();
        edits.add(named("Spanner"));
        edits.take().unwrap();
        edits.add(tagged("Tool"));

        edits.failed(DraftError::Other("offline".into()));

        assert_eq!(edits.take(), Some(named("Spanner").then(tagged("Tool"))));
    }

    #[test]
    fn a_reload_leaves_the_spaces_someone_is_typing() {
        let mut edits = edits();
        store(&mut edits, named("Claw "), 2);

        assert_eq!(edits.over(draft(2, "Claw")).name.as_deref(), Some("Claw "));
        assert_eq!(edits.over(draft(3, "Saw")).name.as_deref(), Some("Saw"));
    }
}
