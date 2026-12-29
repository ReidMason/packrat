use std::collections::{BTreeMap, BTreeSet};

use dioxus::prelude::*;
use ui::{
    button_class, Alert, Badge, Button, ButtonSize, ButtonVariant, EmptyState, Icon, Page,
    PageHeader, Shape, Skeleton, Tone,
};

use super::add_photos::UploadStatus;
use super::discard_dialog::DiscardDialog;
use super::photo_image::PhotoImage;
use super::recent_store::{remember_recent, RecentBrief};
use super::tag_picker::find;
use crate::api_client::{
    self, DraftApproval, DraftDto, DraftError, DraftLocationDto, DraftState, GroupPhotoDto,
    LocatedDraftDto, ModelProblem, SearchTagsRequest, TagDto,
};
use crate::dates::local_date;
use crate::draft_edits::{DraftEdits, SaveState, SaveTo};
use crate::permissions::CanEditAssets;
use crate::polling::use_polled;
use crate::review::{
    describe_inbox, group_photos_changed, inbox_pace, is_ready, update_rows, Done, InboxContents,
    InboxRow, InboxVersion,
};
use crate::uploads::Uploads;
use crate::Route;

#[component]
pub fn Inbox(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let uploads = use_context::<Uploads>();
    let edits = use_context::<DraftEdits>();
    let CanEditAssets(can_edit) = use_context();

    let mut context = use_signal(|| Option::<Result<InboxContext, String>>::None);
    let mut locating = use_signal(|| 0);
    let locate = move || async move {
        let this_time = *locating.peek() + 1;
        locating.set(this_time);
        let loaded = load_context(&api_base(), tenant_id(), auth_token().as_deref()).await;
        // An approval since then may have changed the best locations and added tags.
        if *locating.peek() == this_time {
            context.set(Some(loaded));
        }
    };
    let relocate = move || {
        spawn(locate());
    };

    let InboxVersion(mut inbox_version) = use_context();
    let mut shown = use_signal(Vec::<InboxRow>::new);
    let mut shown_group_photos = use_signal(Vec::<GroupPhotoDto>::new);
    let load = move || async move {
        let _ = (uploads.batches_ended)();
        edits.settled().await;
        // Before the drafts, so a photo split in between shows twice for a moment, not nowhere.
        let group_photos =
            api_client::list_group_photos(&api_base(), tenant_id(), auth_token().as_deref())
                .await
                .map_err(DraftError::Other)?;
        let newest = api_client::list_drafts(&api_base(), tenant_id(), auth_token().as_deref())
            .await
            .map_err(DraftError::Other)?;
        locate().await;
        let mut rows = shown.take();
        rows.retain(|row| row.draft.tenant_id == tenant_id());
        let rows = update_rows(&rows, newest);
        shown.set(rows.clone());
        let before = shown_group_photos.replace(group_photos.clone());
        if group_photos_changed(&before, &group_photos) {
            inbox_version += 1;
        }
        Ok(InboxContents { rows, group_photos })
    };
    let polled = use_polled(load, inbox_pace);
    let mut done = use_signal(BTreeMap::<i64, Done>::new);
    let on_done = move |(id, what)| {
        done.write().insert(id, what);
        inbox_version += 1;
        relocate();
    };
    let mut discarded_group_photos = use_signal(BTreeSet::<i64>::new);
    let inbox = use_memo(move || {
        let inbox = polled.loaded.read().clone()?;
        Some(inbox.map(|inbox| inbox.without(&done.read(), &discarded_group_photos.read())))
    });
    let mut ticked = use_signal(BTreeSet::<i64>::new);
    let mut bulk_errors = use_signal(BTreeMap::<i64, String>::new);
    let bulk_busy = use_signal(|| false);
    let location_of = move |id| {
        let context = context.read();
        let context = context.as_ref()?.as_ref().ok()?;
        let found = context
            .located
            .iter()
            .find(|located| located.draft_id == id)?;
        Some(found.location.clone())
    };
    let known_tags = use_memo(move || {
        let context = context.read();
        Some(context.as_ref()?.as_ref().ok()?.tags.clone())
    });

    rsx! {
        Page {
            PageHeader {
                title: "Inbox",
                actions: rsx! {
                    if can_edit() {
                        AddPhotosLink { tenant_id: tenant_id(), variant: ButtonVariant::Outline }
                    }
                },
            }
            if can_edit() {
                UploadStatus { tenant_id }
            }

            match inbox() {
                None => rsx! { InboxSkeleton {} },
                Some(Err(DraftError::AlreadyHandled(e) | DraftError::Other(e))) => rsx! {
                    Alert { title: "Could not load the inbox", "{e}" }
                },
                Some(Ok(inbox)) if inbox.rows.is_empty() && inbox.group_photos.is_empty() => rsx! {
                    if (uploads.progress)().is_some() {
                        InboxSkeleton {}
                    } else {
                        EmptyState {
                            shape: Shape::Inbox,
                            title: "The inbox is clear",
                            description: "Photos become drafts here, for anyone who can edit assets to review.",
                            action: rsx! {
                                if can_edit() {
                                    AddPhotosLink { tenant_id: tenant_id(), variant: ButtonVariant::Primary }
                                }
                            },
                        }
                    }
                },
                Some(Ok(inbox)) => {
                    let handled_here: Vec<i64> = done.read().keys().copied().collect();
                    let left = inbox.unhandled(&handled_here).count();
                    let any_failed = inbox.any_failed(&handled_here);
                    let model_problem = inbox.model_problem(&handled_here);
                    let choices: Vec<BulkDraft> = inbox
                        .unhandled(&handled_here)
                        .map(|draft| BulkDraft {
                            id: draft.id,
                            approval: approval(draft, location_of(draft.id).as_ref(), &edits.state(draft.id)),
                        })
                        .collect();
                    let InboxContents { rows, group_photos } = inbox;
                    let show_who = rows
                        .iter()
                        .map(|row| &row.draft.added_by)
                        .chain(group_photos.iter().map(|photo| &photo.added_by))
                        .collect::<BTreeSet<_>>()
                        .len()
                        > 1;
                    rsx! {
                        // Not a grid, where the bulk actions could not stay in view.
                        section {
                            class: "space-y-3",
                            div {
                                class: "flex min-h-8 flex-wrap items-center justify-between gap-x-4",
                                h2 { role: "status", class: "text-base font-semibold tracking-[-0.015em]",
                                    {describe_inbox(left, group_photos.len())}
                                }
                                if any_failed {
                                    RetryFailed { tenant_id: tenant_id(), on_retried: move |_| polled.restart() }
                                }
                            }
                            match model_problem {
                                Some(ModelProblem::Unreachable) => rsx! {
                                    Alert {
                                        tone: Tone::Warning,
                                        title: "The model is offline",
                                        "Everything waiting will be processed once it's back. You can fill in drafts yourself in the meantime."
                                    }
                                },
                                Some(ModelProblem::Refused) => rsx! {
                                    Alert {
                                        title: "The model isn't working",
                                        "Ask whoever hosts Packrat to check its model settings. You can fill in drafts yourself in the meantime."
                                    }
                                },
                                None => rsx! {},
                            }
                            if let Some(Err(e)) = &*context.read() {
                                Alert {
                                    title: "Could not load the drafts' locations and tags",
                                    "{e}"
                                    div {
                                        class: "pt-2",
                                        Button {
                                            variant: ButtonVariant::Outline,
                                            size: ButtonSize::Small,
                                            onclick: move |_| relocate(),
                                            "Try again"
                                        }
                                    }
                                }
                            }
                            if !choices.is_empty() {
                                BulkActions {
                                    tenant_id: tenant_id(),
                                    choices,
                                    ticked,
                                    errors: bulk_errors,
                                    busy: bulk_busy,
                                    on_done,
                                    on_refused: move |_| polled.restart(),
                                }
                            }
                            ul {
                                class: ROWS,
                                for InboxRow { draft , handled } in rows {
                                    li { key: "draft-{draft.id}",
                                        DraftRow {
                                            show_who,
                                            location: location_of(draft.id),
                                            known_tags,
                                            done: done.read().get(&draft.id).copied(),
                                            ticked: ticked.read().contains(&draft.id),
                                            on_tick: move |tick| {
                                                bulk_errors.write().remove(&draft.id);
                                                if tick {
                                                    ticked.write().insert(draft.id);
                                                } else {
                                                    ticked.write().remove(&draft.id);
                                                }
                                            },
                                            bulk_busy: bulk_busy(),
                                            bulk_error: bulk_errors.read().get(&draft.id).cloned(),
                                            draft,
                                            handled,
                                            on_done,
                                            on_refused: move |_| polled.restart(),
                                        }
                                    }
                                }
                                // Last, where its drafts will appear, so no draft moves when it goes.
                                for photo in group_photos {
                                    li { key: "group-photo-{photo.id}",
                                        GroupPhotoRow {
                                            show_who,
                                            on_discarded: move |_| {
                                                discarded_group_photos.write().insert(photo.id);
                                                polled.restart();
                                            },
                                            photo,
                                            on_changed: move |_| polled.restart(),
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AddPhotosLink(tenant_id: i64, variant: ButtonVariant) -> Element {
    rsx! {
        Link {
            class: button_class(variant, ButtonSize::Medium),
            to: Route::NewAsset { tenant_id },
            Icon { shape: Shape::Plus, class: "size-4" }
            "Add photos"
        }
    }
}

#[component]
fn InboxSkeleton() -> Element {
    rsx! {
        ul {
            class: ROWS,
            for width in ["w-2/5", "w-3/5", "w-1/3"] {
                li {
                    key: "{width}",
                    class: ROW,
                    div {
                        class: "flex items-center gap-4 p-3 pl-14",
                        Skeleton { class: "size-20 shrink-0" }
                        div {
                            class: "grid flex-1 gap-2",
                            Skeleton { class: "h-4 {width}" }
                            Skeleton { class: "h-3 w-1/4" }
                        }
                    }
                }
            }
        }
        span { role: "status", class: "sr-only", "Loading the inbox" }
    }
}

#[derive(Clone, PartialEq)]
struct InboxContext {
    located: Vec<LocatedDraftDto>,
    tags: Vec<TagDto>,
}

async fn load_context(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<InboxContext, String> {
    let all = SearchTagsRequest { prefix: None };
    Ok(InboxContext {
        located: api_client::locate_drafts(base, tenant_id, token).await?,
        tags: api_client::search_tags(base, tenant_id, &all, token).await?,
    })
}

/// Shares a line with the draft count, so the drafts below stay in place as it comes and goes.
#[component]
fn RetryFailed(tenant_id: i64, on_retried: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let retry = move |_| async move {
        busy.set(true);
        error.set(None);
        let retried =
            api_client::retry_failed(&api_base(), tenant_id, auth_token().as_deref()).await;
        busy.set(false);
        match retried {
            Ok(()) => on_retried.call(()),
            Err(message) => error.set(Some(message)),
        }
    };

    rsx! {
        Button {
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Small,
            loading: busy(),
            onclick: retry,
            "Retry all failed"
        }
        if let Some(message) = error() {
            p { role: "alert", class: "basis-full text-sm font-medium text-destructive", "{message}" }
        }
    }
}

impl DraftLocationDto {
    /// The location to approve into, or `None` if a person has to choose another first.
    fn usable(&self) -> Option<Option<i64>> {
        match self {
            Self::Chosen { id, .. } => Some(Some(*id)),
            Self::Suggested(best) => Some(Some(best.id)),
            Self::None => Some(None),
            Self::Unavailable => None,
        }
    }
}

/// What approving the draft as shown would send, or `None` if a person has to do something first.
fn approval(
    draft: &DraftDto,
    location: Option<&DraftLocationDto>,
    edits: &SaveState,
) -> Option<DraftApproval> {
    let location_id = location?.usable()?;
    let ready = is_ready(draft) && draft.name.is_some() && *edits == SaveState::Saved;
    ready.then_some(DraftApproval {
        location_id,
        revision: draft.revision,
    })
}

#[derive(Clone, Copy, PartialEq)]
struct BulkDraft {
    id: i64,
    approval: Option<DraftApproval>,
}

const CHECKBOX: &str = "size-5 rounded-sm accent-primary focus-ring";
// Separate surfaces, because joined rows this tall read as one block.
const ROWS: &str = "grid grid-cols-1 gap-2";
const ROW: &str = "rounded-card bg-card text-sm shadow-lift";
const ROW_MAIN: &str =
    "relative flex flex-col gap-2 p-3 pl-14 sm:flex-row sm:items-center sm:gap-6 sm:pr-4";
const ROW_ASSET: &str = "flex min-w-0 flex-1 items-center gap-4";
const ROW_TEXT: &str = "grid min-w-0 flex-1 grid-cols-1 content-start gap-1";
const ROW_END: &str = "flex min-h-10 min-w-0 items-center justify-between gap-4 sm:shrink-0";
const ROW_ACTIONS: &str = "flex shrink-0 items-center justify-end gap-1 sm:min-w-32";
const PHOTO: &str = "size-20 shrink-0 rounded-control object-cover";

fn count_drafts(count: usize) -> String {
    match count {
        1 => "1 draft".into(),
        _ => format!("{count} drafts"),
    }
}

/// Approves or discards every ticked draft, one at a time. Those that fail stay ticked.
#[component]
fn BulkActions(
    tenant_id: i64,
    choices: Vec<BulkDraft>,
    ticked: Signal<BTreeSet<i64>>,
    errors: Signal<BTreeMap<i64, String>>,
    busy: Signal<bool>,
    on_done: EventHandler<(i64, Done)>,
    on_refused: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let edits = use_context::<DraftEdits>();
    let mut confirming = use_signal(|| false);
    let mut approving = use_signal(|| false);

    let chosen: Vec<BulkDraft> = choices
        .iter()
        .filter(|draft| ticked.read().contains(&draft.id))
        .copied()
        .collect();
    let approvable: Vec<(i64, DraftApproval)> = chosen
        .iter()
        .filter_map(|draft| Some((draft.id, draft.approval?)))
        .collect();
    let not_ready = chosen.len() - approvable.len();
    let all_ticked = chosen.len() == choices.len();
    let every_id: BTreeSet<i64> = choices.iter().map(|draft| draft.id).collect();
    let chosen_ids: Vec<i64> = chosen.iter().map(|draft| draft.id).collect();

    let mut refuse = move |id: i64, error: DraftError| {
        let (DraftError::AlreadyHandled(message) | DraftError::Other(message)) = error;
        errors.write().insert(id, message);
        on_refused.call(());
    };
    let to_approve = approvable.clone();
    let approve = move |_| {
        let drafts = to_approve.clone();
        busy.set(true);
        approving.set(true);
        errors.write().clear();
        spawn(async move {
            let (base, token) = (api_base(), auth_token());
            for (id, approval) in drafts {
                match api_client::approve_draft(&base, tenant_id, id, approval, token.as_deref())
                    .await
                {
                    Ok(asset) => {
                        remember_recent(recent, asset.tenant_id, asset.id, asset.name);
                        ticked.write().remove(&id);
                        on_done.call((id, Done::Cleared));
                    }
                    Err(error) => refuse(id, error),
                }
            }
            approving.set(false);
            busy.set(false);
        });
    };
    let discard = move |_| {
        let ids = chosen_ids.clone();
        busy.set(true);
        errors.write().clear();
        spawn(async move {
            let (base, token) = (api_base(), auth_token());
            for id in ids {
                match api_client::discard_draft(&base, tenant_id, id, token.as_deref()).await {
                    Ok(()) => {
                        edits.abandon(id);
                        ticked.write().remove(&id);
                        on_done.call((id, Done::Cleared));
                    }
                    Err(error) => refuse(id, error),
                }
            }
            confirming.set(false);
            busy.set(false);
        });
    };

    let surface = if chosen.is_empty() {
        ""
    } else {
        "bg-popover shadow-overlay"
    };
    rsx! {
        div {
            class: "sticky top-3 z-10 grid gap-2 rounded-card py-3 pr-3 pl-[1.125rem] text-sm motion-safe:transition-[background-color,box-shadow] motion-safe:duration-press motion-safe:ease-flow {surface}",
            div {
                class: "flex min-h-10 flex-wrap items-center gap-2",
                label {
                    class: "mr-auto flex min-h-10 cursor-pointer items-center gap-3 pr-2 font-medium",
                    input {
                        r#type: "checkbox",
                        class: CHECKBOX,
                        checked: all_ticked,
                        disabled: busy(),
                        onchange: move |e| {
                            errors.write().clear();
                            ticked.set(if e.checked() { every_id.clone() } else { BTreeSet::new() });
                        },
                    }
                    if chosen.is_empty() { "Select all" } else { "{chosen.len()} selected" }
                }
                if !chosen.is_empty() {
                    Button {
                        variant: ButtonVariant::Outline,
                        disabled: busy(),
                        onclick: move |_| confirming.set(true),
                        "Discard {chosen.len()}"
                    }
                    Button {
                        loading: approving(),
                        disabled: busy() || approvable.is_empty(),
                        onclick: approve,
                        "Approve {approvable.len()}"
                    }
                }
            }
            if not_ready > 0 && !busy() {
                p { class: "pb-1 text-muted-foreground",
                    "{count_drafts(not_ready)} can't be approved yet. Approving needs suggested details, a name and a usable location."
                }
            }
        }
        DiscardDialog {
            open: confirming,
            title: "Discard {count_drafts(chosen.len())}?",
            description: if chosen.len() == 1 { "Its photo is deleted too. This can't be undone." } else { "Their photos are deleted too. This can't be undone." },
            busy: busy(),
            error: None,
            on_discard: discard,
        }
    }
}

/// A draft that can be approved into the `location` it shows. Once approved it stays in place, so
/// the next draft does not move under a second tap. A draft that becomes ready keeps its height for
/// the same reason.
#[component]
fn DraftRow(
    show_who: bool,
    draft: DraftDto,
    handled: bool,
    done: Option<Done>,
    ticked: bool,
    on_tick: EventHandler<bool>,
    bulk_busy: bool,
    bulk_error: Option<String>,
    location: Option<DraftLocationDto>,
    known_tags: ReadSignal<Option<Vec<TagDto>>>,
    on_done: EventHandler<(i64, Done)>,
    on_refused: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let edits = use_context::<DraftEdits>();

    let (tenant_id, id) = (draft.tenant_id, draft.id);
    let mut sent = use_signal(|| Option::<DraftLocationDto>::None);
    let mut error = use_signal(|| Option::<String>::None);
    // Room for the tags still to come, so the draft keeps its height when they do.
    let room_for_tags = use_hook(|| draft.state.is_unfinished());

    let state = edits.state(id);
    let approving = sent().is_some() && done.is_none();
    let location = sent().or(location);
    let one_tap = approval(&draft, location.as_ref(), &state)
        .filter(|_| done.is_none() && (approving || !handled));

    let shown_location = location.clone();
    let mut approve = move |approval: DraftApproval| {
        let to = SaveTo {
            api_base: api_base(),
            token: auth_token(),
            tenant_id,
            draft_id: id,
        };
        sent.set(shown_location.clone());
        error.set(None);
        spawn(async move {
            let done = api_client::approve_draft(
                &to.api_base,
                tenant_id,
                id,
                approval,
                to.token.as_deref(),
            )
            .await;
            match done {
                Ok(asset) => {
                    remember_recent(recent, asset.tenant_id, asset.id, asset.name);
                    on_done.call((id, Done::Approved(asset.id)));
                }
                Err(e) => {
                    sent.set(None);
                    match e {
                        DraftError::AlreadyHandled(message) => edits.already_handled(to, message),
                        DraftError::Other(message) => error.set(Some(message)),
                    }
                    on_refused.call(());
                }
            }
        });
    };

    let to = match done {
        Some(Done::Approved(asset_id)) => Route::AssetDetail {
            tenant_id,
            id: asset_id,
        },
        _ => Route::DraftDetail { tenant_id, id },
    };

    let over = done.is_some() || handled;
    let photo_class = if over && !approving {
        format!("{PHOTO} opacity-60")
    } else {
        PHOTO.to_string()
    };

    rsx! {
        div {
            class: "{ROW} has-[input:checked]:ring-2 has-[input:checked]:ring-primary motion-safe:transition-shadow motion-safe:duration-press motion-safe:ease-flow",
            div {
                class: ROW_MAIN,
                Link {
                    class: "group {ROW_ASSET} rounded-control focus-ring",
                    to,
                    PhotoImage {
                        url: api_client::draft_photo_url(&api_base(), tenant_id, id),
                        alt: "Photo added by {draft.added_by}",
                        class: photo_class,
                    }
                    div {
                        class: ROW_TEXT,
                        div {
                            class: "flex min-h-6 items-center gap-2",
                            p { class: "truncate text-base font-semibold tracking-[-0.015em] underline-offset-4 group-hover:underline",
                                if let Some(name) = &draft.name { "{name}" } else { "No name yet" }
                            }
                            if draft.is_container {
                                Badge { "Container" }
                            }
                        }
                        div {
                            class: "min-h-5",
                            match &location {
                                Some(DraftLocationDto::Chosen { name, .. }) => rsx! {
                                    p { class: "truncate", title: "{name}", "In {name}" }
                                },
                                Some(DraftLocationDto::Suggested(best)) => {
                                    let why = best.reasons.join(" · ");
                                    rsx! {
                                        p { class: "truncate", title: "In {best.name} · Suggested · {why}",
                                            "In {best.name}"
                                            span { class: "text-muted-foreground", " · Suggested" }
                                        }
                                    }
                                }
                                Some(DraftLocationDto::Unavailable) => rsx! {
                                    p { class: "font-medium text-destructive", "Its location is gone. Open it to choose another." }
                                },
                                Some(DraftLocationDto::None) if !draft.state.is_unfinished() => rsx! {
                                    p { class: "text-muted-foreground", "No location" }
                                },
                                Some(DraftLocationDto::None) | None => rsx! {},
                            }
                        }
                        DraftTags { tags: draft.tags.clone(), known: known_tags, room_for_tags }
                    }
                }
                if !over {
                    label {
                        class: "absolute inset-y-0 left-0 flex w-14 cursor-pointer items-center justify-center",
                        input {
                            r#type: "checkbox",
                            class: CHECKBOX,
                            aria_label: format!("Select {}", draft.name.as_deref().unwrap_or("draft without a name")),
                            checked: ticked,
                            disabled: bulk_busy || approving,
                            onchange: move |e| on_tick.call(e.checked()),
                        }
                    }
                }
                div {
                    class: ROW_END,
                    Added { who: show_who.then(|| draft.added_by.clone()), created: draft.created.clone() }
                    div {
                        class: ROW_ACTIONS,
                        if let Some(approval) = one_tap {
                            Button {
                                variant: ButtonVariant::Outline,
                                loading: approving,
                                disabled: bulk_busy,
                                onclick: move |_| approve(approval),
                                "Approve"
                                span { class: "sr-only", {draft.name.clone().unwrap_or_default()} }
                            }
                        } else if done.is_some() {
                            span { role: "status", Badge { tone: Tone::Success, "Approved" } }
                        } else if handled {
                            p { class: "text-muted-foreground", "Already handled" }
                        } else {
                            StateBadge {
                                state: draft.state,
                                retrying: draft.retrying,
                                model_problem: draft.model_problem,
                            }
                        }
                    }
                }
            }
            match state {
                SaveState::Failed(DraftError::AlreadyHandled(e)) => rsx! { RowError { "{e}" } },
                SaveState::Failed(DraftError::Other(_)) => rsx! {
                    RowError { "Some edits are not saved. Open the draft to try again." }
                },
                _ => rsx! {},
            }
            if let Some(message) = error().or(bulk_error) {
                RowError { "{message}" }
            }
        }
    }
}

#[component]
fn RowError(children: Element) -> Element {
    rsx! {
        p { role: "alert", class: "px-4 pb-4 font-medium text-destructive", {children} }
    }
}

/// When something was added, and who by if more than one person has things in the inbox.
#[component]
fn Added(who: Option<String>, created: String) -> Element {
    rsx! {
        p { class: "min-w-0 truncate text-xs sm:max-w-52 text-muted-foreground",
            time { datetime: "{created}", {local_date(&created)} }
            if let Some(who) = who {
                " · {who}"
            }
        }
    }
}

#[component]
fn GroupPhotoRow(
    show_who: bool,
    photo: GroupPhotoDto,
    on_discarded: EventHandler<()>,
    on_changed: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let (tenant_id, id) = (photo.tenant_id, photo.id);
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let discard = move |_| async move {
        busy.set(true);
        error.set(None);
        let token = auth_token();
        let discarded =
            api_client::discard_group_photo(&api_base(), tenant_id, id, token.as_deref()).await;
        match discarded {
            Ok(()) | Err(DraftError::AlreadyHandled(_)) => on_discarded.call(()),
            Err(DraftError::Other(message)) => {
                busy.set(false);
                error.set(Some(message));
            }
        }
    };

    let retry = move |_| async move {
        busy.set(true);
        error.set(None);
        let token = auth_token();
        let retried =
            api_client::retry_group_photo(&api_base(), tenant_id, id, token.as_deref()).await;
        busy.set(false);
        match retried {
            Ok(()) | Err(DraftError::AlreadyHandled(_)) => on_changed.call(()),
            Err(DraftError::Other(message)) => error.set(Some(message)),
        }
    };

    rsx! {
        div {
            class: ROW,
            div {
                class: ROW_MAIN,
                div {
                    class: ROW_ASSET,
                    PhotoImage {
                        url: api_client::group_photo_url(&api_base(), tenant_id, id),
                        alt: "Group photo added by {photo.added_by}",
                        class: PHOTO,
                    }
                    div {
                        class: ROW_TEXT,
                        div {
                            class: "flex min-h-6 items-center gap-2",
                            p { class: "truncate text-base font-semibold tracking-[-0.015em]", "Group photo" }
                            StateBadge {
                                state: photo.state,
                                retrying: photo.retrying,
                                model_problem: photo.model_problem,
                            }
                        }
                        p { class: "text-muted-foreground",
                            if photo.state == DraftState::Failed {
                                "The things in it could not be found"
                            } else {
                                "Each thing in it will become a draft"
                            }
                        }
                    }
                }
                div {
                    class: ROW_END,
                    Added { who: show_who.then(|| photo.added_by.clone()), created: photo.created.clone() }
                    div {
                        class: ROW_ACTIONS,
                        if photo.state == DraftState::Failed {
                            Button {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Small,
                                loading: busy() && !confirming(),
                                onclick: retry,
                                "Retry"
                                span { class: "sr-only", "group photo" }
                            }
                        }
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Small,
                            disabled: busy(),
                            onclick: move |_| {
                                error.set(None);
                                confirming.set(true);
                            },
                            "Discard"
                            span { class: "sr-only", "group photo" }
                        }
                    }
                }
            }
            if let Some(message) = error().filter(|_| !confirming()) {
                RowError { "{message}" }
            }
        }
        DiscardDialog {
            open: confirming,
            title: "Discard this group photo?",
            description: "This can't be undone.",
            busy: busy(),
            error: error(),
            on_discard: discard,
        }
    }
}

#[component]
fn DraftTags(
    tags: Vec<String>,
    known: ReadSignal<Option<Vec<TagDto>>>,
    room_for_tags: bool,
) -> Element {
    let known = known.read();
    let is_new = |name: &str| {
        let known = known.as_deref();
        known.is_some_and(|known| find(known, name).is_none())
    };
    if tags.is_empty() && !room_for_tags {
        return rsx! {};
    }
    rsx! {
        ul {
            class: if room_for_tags { "flex flex-wrap content-start gap-1 min-h-13 sm:min-h-6" } else { "flex flex-wrap gap-1" },
            aria_label: "Tags",
            for name in tags {
                li {
                    key: "{name}",
                    class: "inline-flex h-6 max-w-full items-center gap-1 rounded-full border border-border bg-well px-2.5 text-xs font-medium",
                    span { class: "truncate", "{name}" }
                    if is_new(&name) {
                        span { class: "shrink-0 text-muted-foreground", "· new" }
                    }
                }
            }
        }
    }
}

#[component]
fn StateBadge(state: DraftState, retrying: bool, model_problem: Option<ModelProblem>) -> Element {
    let (label, tone) = match state {
        _ if model_problem.is_some() => ("Waiting", Tone::Neutral),
        DraftState::Waiting if retrying => ("Will retry", Tone::Neutral),
        DraftState::Waiting => ("Waiting", Tone::Neutral),
        DraftState::Processing => ("Processing", Tone::Info),
        DraftState::Ready => ("Ready", Tone::Success),
        DraftState::Failed => ("Failed", Tone::Destructive),
    };
    rsx! {
        Badge { tone, "{label}" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::sample_draft;

    #[test]
    fn only_a_ready_named_and_saved_draft_with_a_usable_location_can_be_approved() {
        let ready = DraftDto {
            name: Some("Razor".into()),
            ..sample_draft(1)
        };
        let nowhere = Some(&DraftLocationDto::None);
        let drawer = DraftLocationDto::Chosen {
            id: 7,
            name: "Drawer".into(),
        };
        let saved = SaveState::Saved;

        let into = |location| approval(&ready, location, &saved).map(|a| a.location_id);
        assert_eq!(into(nowhere), Some(None));
        assert_eq!(into(Some(&drawer)), Some(Some(7)));
        assert_eq!(into(Some(&DraftLocationDto::Unavailable)), None);
        assert_eq!(into(None), None);

        assert!(approval(&ready, nowhere, &SaveState::Saving).is_none());
        assert!(approval(&sample_draft(1), nowhere, &saved).is_none());
        let waiting = DraftDto {
            state: DraftState::Waiting,
            ..ready.clone()
        };
        assert!(approval(&waiting, nowhere, &saved).is_none());
    }
}
