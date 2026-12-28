//! Reviewing drafts one after another.
use std::collections::{BTreeMap, BTreeSet};

use dioxus::prelude::*;

use crate::api_client::{self, DraftDto, DraftState, GroupPhotoDto, ModelProblem};
use crate::polling::Pace;
use crate::Route;

/// Goes up when the number of things in the inbox may have changed while it stays open.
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
    pace_in(draft.state, draft.retrying, draft.model_problem)
}

fn pace_in(state: DraftState, retrying: bool, problem: Option<ModelProblem>) -> Option<Pace> {
    match state {
        DraftState::Waiting | DraftState::Processing if problem.is_some() => Some(Pace::Slow),
        DraftState::Waiting if retrying => Some(Pace::Slow),
        DraftState::Waiting | DraftState::Processing => Some(Pace::Fast),
        DraftState::Ready | DraftState::Failed => None,
    }
}

pub fn inbox_pace(inbox: &InboxContents) -> Option<Pace> {
    let drafts = inbox.unhandled(&[]).filter_map(pace);
    let photos = inbox.group_photos.iter();
    let photos = photos.filter_map(|p| pace_in(p.state, p.retrying, p.model_problem));
    let soonest = drafts.chain(photos).min()?;
    let model_down = inbox.model_problem(&[]).is_some();
    Some(if model_down { Pace::Slow } else { soonest })
}

/// What this person did with a draft since the inbox was opened.
#[derive(Clone, Copy, PartialEq)]
pub enum Done {
    /// Approved on its own row, which then links to the asset with this id.
    Approved(i64),
    /// Discarded, or approved with others, so its row goes at once.
    Cleared,
}

/// What the inbox shows.
#[derive(Clone, PartialEq)]
pub struct InboxContents {
    pub rows: Vec<InboxRow>,
    pub group_photos: Vec<GroupPhotoDto>,
}

impl InboxContents {
    /// Leaves out what this person has dealt with. A draft approved on its own row keeps its place
    /// while others are left, so none of them moves under a second tap.
    pub fn without(
        mut self,
        done: &BTreeMap<i64, Done>,
        discarded_group_photos: &BTreeSet<i64>,
    ) -> Self {
        let handled_here: Vec<i64> = done.keys().copied().collect();
        let any_left = self.unhandled(&handled_here).next().is_some();
        self.rows.retain(|row| match done.get(&row.draft.id) {
            Some(Done::Cleared) => false,
            Some(Done::Approved(_)) => any_left,
            None => true,
        });
        self.group_photos
            .retain(|photo| !discarded_group_photos.contains(&photo.id));
        self
    }

    /// The drafts still to deal with, without those `approved` since the inbox was read.
    pub fn unhandled<'a>(&'a self, approved: &'a [i64]) -> impl Iterator<Item = &'a DraftDto> {
        self.rows
            .iter()
            .filter(|row| !row.handled && !approved.contains(&row.draft.id))
            .map(|row| &row.draft)
    }

    /// Whether anything still in the inbox is left for a person to retry.
    pub fn any_failed(&self, approved: &[i64]) -> bool {
        let drafts = self.unhandled(approved).map(|draft| draft.state);
        let photos = self.group_photos.iter().map(|photo| photo.state);
        drafts
            .chain(photos)
            .any(|state| state == DraftState::Failed)
    }

    /// Why the model can't be used, if anything still in the inbox is waiting for it.
    pub fn model_problem(&self, approved: &[i64]) -> Option<ModelProblem> {
        let drafts = self.unhandled(approved).map(|draft| draft.model_problem);
        let photos = self.group_photos.iter().map(|photo| photo.model_problem);
        drafts.chain(photos).flatten().next()
    }
}

/// Whether group photos came or went, even if there are as many as before.
pub fn group_photos_changed(before: &[GroupPhotoDto], now: &[GroupPhotoDto]) -> bool {
    let ids = |photos: &[GroupPhotoDto]| -> Vec<i64> { photos.iter().map(|p| p.id).collect() };
    ids(before) != ids(now)
}

/// How much is left to deal with, as people read it.
pub fn describe_inbox(drafts: usize, group_photos: usize) -> String {
    let count = |number: usize, name: &str| match number {
        0 => None,
        1 => Some(format!("1 {name}")),
        number => Some(format!("{number} {name}s")),
    };
    let counts = [count(drafts, "draft"), count(group_photos, "group photo")];
    let counts: Vec<_> = counts.into_iter().flatten().collect();
    if counts.is_empty() {
        return "The inbox is clear.".into();
    }
    counts.join(" and ")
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
pub fn sample_group_photo(id: i64) -> GroupPhotoDto {
    GroupPhotoDto {
        id,
        tenant_id: 1,
        added_by: "ada@example.com".into(),
        created: String::new(),
        state: DraftState::Waiting,
        retrying: false,
        model_problem: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let newest = drafts.iter().copied().cloned().collect();
            inbox_pace(&inbox(update_rows(&[], newest), vec![]))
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
        let none_left = inbox(update_rows(&shown, vec![]), vec![]);
        assert_eq!(inbox_pace(&none_left), None);
    }

    fn inbox(rows: Vec<InboxRow>, group_photos: Vec<GroupPhotoDto>) -> InboxContents {
        InboxContents { rows, group_photos }
    }

    #[test]
    fn polling_goes_on_while_a_group_photo_may_still_be_split() {
        let photo = |state| GroupPhotoDto {
            state,
            ..sample_group_photo(1)
        };
        let ready = || update_rows(&[], vec![draft(1, DraftState::Ready)]);
        let pace = |photo| inbox_pace(&inbox(ready(), vec![photo]));

        assert_eq!(pace(photo(DraftState::Waiting)), Some(Pace::Fast));
        assert_eq!(pace(photo(DraftState::Processing)), Some(Pace::Fast));
        assert_eq!(pace(photo(DraftState::Failed)), None);
        let retrying = GroupPhotoDto {
            retrying: true,
            ..photo(DraftState::Waiting)
        };
        assert_eq!(pace(retrying), Some(Pace::Slow));
        let blocked = GroupPhotoDto {
            model_problem: Some(ModelProblem::Unreachable),
            ..photo(DraftState::Waiting)
        };
        assert_eq!(pace(blocked), Some(Pace::Slow));
    }

    #[test]
    fn retrying_is_offered_if_a_draft_or_group_photo_still_in_the_inbox_failed() {
        let photo = |state| GroupPhotoDto {
            state,
            ..sample_group_photo(1)
        };
        let failed = || update_rows(&[], vec![draft(1, DraftState::Failed)]);

        assert!(inbox(failed(), vec![]).any_failed(&[]));
        assert!(inbox(vec![], vec![photo(DraftState::Failed)]).any_failed(&[]));
        assert!(!inbox(vec![], vec![photo(DraftState::Waiting)]).any_failed(&[]));
        // A draft and a group photo can have the same id.
        let both = inbox(failed(), vec![photo(DraftState::Failed)]);
        assert!(both.any_failed(&[1]));

        assert!(!inbox(failed(), vec![]).any_failed(&[1]));
        let handled = update_rows(&failed(), vec![]);
        assert!(!inbox(handled, vec![]).any_failed(&[]));
    }

    #[test]
    fn the_model_problem_is_known_even_if_only_group_photos_wait_for_it() {
        let refused = Some(ModelProblem::Refused);
        let photo = GroupPhotoDto {
            model_problem: refused,
            ..sample_group_photo(1)
        };
        let blocked = DraftDto {
            model_problem: refused,
            ..draft(1, DraftState::Waiting)
        };
        let ready = || update_rows(&[], vec![draft(2, DraftState::Ready)]);

        assert_eq!(inbox(ready(), vec![]).model_problem(&[]), None);
        assert_eq!(
            inbox(vec![], vec![photo.clone()]).model_problem(&[]),
            refused
        );
        assert_eq!(inbox(ready(), vec![photo]).model_problem(&[2]), refused);
        let rows = update_rows(&[], vec![blocked]);
        assert_eq!(inbox(rows.clone(), vec![]).model_problem(&[]), refused);
        assert_eq!(inbox(rows, vec![]).model_problem(&[1]), None);
    }

    #[test]
    fn one_group_photo_taking_the_place_of_another_is_a_change() {
        let photos =
            |ids: &[i64]| -> Vec<_> { ids.iter().copied().map(sample_group_photo).collect() };
        let processing = GroupPhotoDto {
            state: DraftState::Processing,
            ..sample_group_photo(1)
        };

        assert!(group_photos_changed(&photos(&[1, 2]), &photos(&[2, 3])));
        assert!(group_photos_changed(&photos(&[1]), &[]));
        assert!(group_photos_changed(&[], &photos(&[1])));
        assert!(!group_photos_changed(&photos(&[1]), &[processing]));
    }

    #[test]
    fn group_photos_are_counted_separately_from_drafts() {
        assert_eq!(describe_inbox(0, 0), "The inbox is clear.");
        assert_eq!(describe_inbox(1, 0), "1 draft");
        assert_eq!(describe_inbox(0, 2), "2 group photos");
        assert_eq!(describe_inbox(3, 1), "3 drafts and 1 group photo");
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

    #[test]
    fn what_this_person_dealt_with_leaves_the_inbox() {
        let inbox = InboxContents {
            rows: update_rows(&[], [1, 2, 3].map(sample_draft).to_vec()),
            group_photos: vec![sample_group_photo(1), sample_group_photo(2)],
        };
        let left = |done: &[(i64, Done)], photos: &[i64]| {
            let done = done.iter().copied().collect();
            let inbox = inbox
                .clone()
                .without(&done, &photos.iter().copied().collect());
            let rows: Vec<i64> = inbox.rows.iter().map(|row| row.draft.id).collect();
            let photos: Vec<i64> = inbox.group_photos.iter().map(|photo| photo.id).collect();
            (rows, photos)
        };

        assert_eq!(left(&[], &[]), (vec![1, 2, 3], vec![1, 2]));
        assert_eq!(
            left(&[(1, Done::Cleared), (2, Done::Approved(9))], &[1]),
            (vec![2, 3], vec![2])
        );
        let all = [
            (1, Done::Cleared),
            (2, Done::Approved(9)),
            (3, Done::Approved(10)),
        ];
        assert_eq!(left(&all, &[1, 2]), (vec![], vec![]));
    }
}
