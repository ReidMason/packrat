//! Reviewing drafts one after another.
use dioxus::prelude::*;

use crate::api_client::{self, DraftDto};
use crate::Route;

/// Goes up when a draft is approved from the inbox, which stays open.
#[derive(Clone, Copy)]
pub struct InboxVersion(pub Signal<u32>);

impl InboxVersion {
    pub fn new() -> Self {
        Self(Signal::new(0))
    }
}

/// Whether a draft can be reviewed now, rather than once its details have been suggested.
pub fn is_ready(_draft: &DraftDto) -> bool {
    true
}

/// The ready draft after this one, starting again from the oldest at the end of the inbox.
fn next_ready(drafts: &[DraftDto], after: i64) -> Option<i64> {
    let ready = || drafts.iter().filter(|d| is_ready(d) && d.id != after);
    ready()
        .find(|d| d.id > after)
        .or_else(|| ready().next())
        .map(|d| d.id)
}

/// Where to go once a draft is handled: the next ready one, or the inbox if there is none.
pub async fn after(base: &str, tenant_id: i64, id: i64, token: Option<&str>) -> Route {
    let drafts = api_client::list_drafts(base, tenant_id, token).await;
    match next_ready(&drafts.unwrap_or_default(), id) {
        Some(id) => Route::DraftDetail { tenant_id, id },
        None => Route::Inbox { tenant_id },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next_among(ids: &[i64], after: i64) -> Option<i64> {
        let drafts: Vec<DraftDto> = ids
            .iter()
            .map(|id| DraftDto {
                id: *id,
                tenant_id: 1,
                added_by: "ada@example.com".into(),
                created: String::new(),
                name: None,
                description: None,
                tags: vec![],
                location_id: None,
                is_container: false,
                edited_fields: vec![],
            })
            .collect();
        next_ready(&drafts, after)
    }

    #[test]
    fn review_moves_on_through_the_inbox_then_back_to_drafts_that_were_skipped() {
        assert_eq!(next_among(&[1, 3, 5], 3), Some(5));
        assert_eq!(next_among(&[1, 4, 5], 3), Some(4));
        assert_eq!(next_among(&[1, 2], 5), Some(1));
    }

    #[test]
    fn a_draft_that_was_just_handled_never_comes_next() {
        assert_eq!(next_among(&[3], 3), None);
        assert_eq!(next_among(&[], 3), None);
    }
}
