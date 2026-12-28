//! Reviewing drafts one after another.
use dioxus::prelude::*;

use crate::api_client::{self, DraftDto, DraftState};
use crate::polling::Pace;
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
pub fn is_ready(draft: &DraftDto) -> bool {
    draft.state == DraftState::Ready
}

/// How soon the draft may change by itself, or `None` if it won't.
pub fn pace(draft: &DraftDto) -> Option<Pace> {
    match draft.state {
        DraftState::Waiting | DraftState::Processing if draft.model_problem.is_some() => {
            Some(Pace::Slow)
        }
        DraftState::Waiting if draft.retrying => Some(Pace::Slow),
        DraftState::Waiting | DraftState::Processing => Some(Pace::Fast),
        DraftState::Ready | DraftState::Failed => None,
    }
}

pub fn inbox_pace(rows: &[InboxRow]) -> Option<Pace> {
    let unhandled = || rows.iter().filter(|row| !row.handled);
    let soonest = unhandled().filter_map(|row| pace(&row.draft)).min();
    let model_down = unhandled().any(|row| row.draft.model_problem.is_some());
    soonest.map(|pace| if model_down { Pace::Slow } else { pace })
}

/// A draft as the inbox shows it.
#[derive(Clone, PartialEq)]
pub struct InboxRow {
    pub draft: DraftDto,
    /// Approved or discarded since it was first shown.
    pub handled: bool,
}

/// Updates the rows on screen from the newest drafts. Handled drafts keep their place, so nothing
/// moves under someone's finger.
pub fn update_rows(shown: &[InboxRow], newest: Vec<DraftDto>) -> Vec<InboxRow> {
    let handled = shown
        .iter()
        .filter(|row| !newest.iter().any(|draft| draft.id == row.draft.id))
        .map(|row| InboxRow {
            draft: row.draft.clone(),
            handled: true,
        });
    let mut rows: Vec<InboxRow> = handled.collect();
    rows.extend(newest.into_iter().map(|draft| InboxRow {
        draft,
        handled: false,
    }));
    rows.sort_by_key(|row| row.draft.id);
    rows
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
pub fn sample_draft(id: i64) -> DraftDto {
    DraftDto {
        id,
        tenant_id: 1,
        added_by: "ada@example.com".into(),
        created: String::new(),
        state: DraftState::Ready,
        retrying: false,
        model_problem: None,
        name: None,
        description: None,
        tags: vec![],
        location_id: None,
        is_container: false,
        edited_fields: vec![],
        revision: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_client::ModelProblem;

    fn draft(id: i64, state: DraftState) -> DraftDto {
        DraftDto {
            state,
            ..sample_draft(id)
        }
    }

    fn next_among(ids: &[i64], after: i64) -> Option<i64> {
        let drafts: Vec<DraftDto> = ids.iter().map(|id| draft(*id, DraftState::Ready)).collect();
        next_ready(&drafts, after)
    }

    #[test]
    fn review_skips_drafts_that_are_not_ready() {
        let drafts = [
            draft(1, DraftState::Ready),
            draft(2, DraftState::Failed),
            draft(3, DraftState::Processing),
            draft(4, DraftState::Waiting),
        ];

        assert_eq!(next_ready(&drafts, 1), None);
        assert_eq!(next_ready(&drafts, 2), Some(1));
    }

    #[test]
    fn polling_slows_down_when_nothing_can_change_soon() {
        let retrying = DraftDto {
            retrying: true,
            ..draft(1, DraftState::Waiting)
        };
        let processing = draft(2, DraftState::Processing);
        let (ready, failed) = (draft(3, DraftState::Ready), draft(4, DraftState::Failed));
        let pace = |drafts: &[&DraftDto]| {
            inbox_pace(&update_rows(&[], drafts.iter().copied().cloned().collect()))
        };

        assert_eq!(pace(&[&ready, &failed]), None);
        assert_eq!(pace(&[&retrying, &ready]), Some(Pace::Slow));
        assert_eq!(pace(&[&retrying, &processing]), Some(Pace::Fast));

        let blocked = DraftDto {
            model_problem: Some(ModelProblem::Unreachable),
            ..draft(5, DraftState::Waiting)
        };
        let waiting = draft(6, DraftState::Waiting);
        assert_eq!(pace(&[&blocked, &waiting]), Some(Pace::Slow));

        let shown = update_rows(&[], vec![processing]);
        assert_eq!(inbox_pace(&update_rows(&shown, vec![])), None);
    }

    #[test]
    fn handled_drafts_keep_their_place_when_the_inbox_is_read_again() {
        let ready = |id| draft(id, DraftState::Ready);
        let shown = update_rows(&[], vec![ready(1), draft(2, DraftState::Waiting), ready(3)]);

        let rows = update_rows(&shown, vec![ready(2), ready(3), ready(4)]);

        let rows: Vec<_> = rows
            .iter()
            .map(|row| (row.draft.id, row.draft.state, row.handled))
            .collect();
        assert_eq!(
            rows,
            [
                (1, DraftState::Ready, true),
                (2, DraftState::Ready, false),
                (3, DraftState::Ready, false),
                (4, DraftState::Ready, false),
            ]
        );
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
