use std::collections::{BTreeMap, BTreeSet};

use dioxus::prelude::*;

use super::add_photos::UploadStatus;
use super::confirm_discard::ConfirmDiscard;
use super::photo_image::PhotoImage;
use super::recent_store::{remember_recent, RecentBrief};
use super::tag_picker::{find, NewBadge};
use crate::api_client::{
    self, DraftApproval, DraftDto, DraftError, DraftLocationDto, DraftState, GroupPhotoDto,
    LocatedDraftDto, ModelProblem, SearchTagsRequest, TagDto,
};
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
        div {
            class: "max-w-2xl mx-auto px-4 py-8 space-y-6",

            div {
                class: "space-y-1",
                h1 { class: "text-2xl font-semibold text-ui-text tracking-tight", "Inbox" }
                p { class: "text-sm text-ui-text-muted leading-relaxed",
                    "Photos become drafts here, shared with everyone who can edit assets in this workspace."
                }
            }

            if can_edit() {
                Link {
                    class: "inline-flex rounded-lg border border-ui-primary px-4 py-2.5 text-sm font-medium text-ui-primary hover:bg-ui-primary/10",
                    to: Route::NewAsset { tenant_id: tenant_id() },
                    "Add photos"
                }
                UploadStatus { tenant_id }
            }

            match inbox() {
                None => rsx! {
                    p { class: "text-sm text-ui-text-muted", "Loading…" }
                },
                Some(Err(DraftError::AlreadyHandled(e) | DraftError::Other(e))) => rsx! {
                    p { class: "text-sm text-ui-error", "{e}" }
                },
                Some(Ok(inbox)) if inbox.rows.is_empty() && inbox.group_photos.is_empty() => rsx! {
                    p { class: "text-sm text-ui-text-muted",
                        if (uploads.progress)().is_some() { "Drafts will appear here once the photos are uploaded." } else { "The inbox is clear." }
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
                    rsx! {
                        section {
                            class: "space-y-3",
                            div {
                                class: "flex flex-wrap items-center justify-between gap-x-4",
                                p { role: "status", class: "text-sm text-ui-text-muted",
                                    {describe_inbox(left, group_photos.len())}
                                }
                                if any_failed {
                                    RetryFailed { tenant_id: tenant_id(), on_retried: move |_| polled.restart() }
                                }
                            }
                            match model_problem {
                                Some(ModelProblem::Unreachable) => rsx! {
                                    p { role: "status", class: "text-sm text-ui-text-muted",
                                        "The model is offline. Everything waiting will be processed once it's back. You can fill in drafts yourself in the meantime."
                                    }
                                },
                                Some(ModelProblem::Refused) => rsx! {
                                    p { role: "status", class: "text-sm text-ui-error",
                                        "The model isn't working. Ask whoever hosts Packrat to check its model settings. Everything waiting will be processed once it works. You can fill in drafts yourself in the meantime."
                                    }
                                },
                                None => rsx! {},
                            }
                            if let Some(Err(e)) = &*context.read() {
                                p { role: "alert", class: "text-sm text-ui-error",
                                    "Could not load the locations and tags of the drafts. {e} "
                                    button {
                                        r#type: "button",
                                        class: "font-medium text-ui-primary hover:underline",
                                        onclick: move |_| relocate(),
                                        "Try again"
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
                                class: "space-y-3",
                                for InboxRow { draft , handled } in rows {
                                    li { key: "draft-{draft.id}",
                                        DraftRow {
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
        button {
            r#type: "button",
            class: "text-sm font-medium text-ui-primary hover:underline disabled:opacity-50",
            disabled: busy(),
            onclick: retry,
            if busy() { "Retrying…" } else { "Retry all failed" }
        }
        if let Some(message) = error() {
            p { role: "alert", class: "basis-full text-sm text-ui-error", "{message}" }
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

    rsx! {
        div {
            class: "sticky top-0 z-10 space-y-2 bg-ui-bg py-2",
            div {
                class: "flex min-h-10 flex-wrap items-center gap-x-4 gap-y-2 text-sm",
                label {
                    class: "flex items-center gap-3 pl-3 text-ui-text",
                    input {
                        r#type: "checkbox",
                        class: "size-5 accent-ui-primary",
                        checked: all_ticked,
                        disabled: busy() || confirming(),
                        onchange: move |e| {
                            errors.write().clear();
                            ticked.set(if e.checked() { every_id.clone() } else { BTreeSet::new() });
                        },
                    }
                    if chosen.is_empty() { "Select all" } else { "{chosen.len()} selected" }
                }
                if !chosen.is_empty() && !confirming() {
                    button {
                        r#type: "button",
                        class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2 font-medium hover:opacity-90 disabled:opacity-50",
                        disabled: busy() || approvable.is_empty(),
                        onclick: approve,
                        if busy() { "Approving…" } else { "Approve {approvable.len()}" }
                    }
                    button {
                        r#type: "button",
                        class: "rounded-lg border border-ui-error/60 px-4 py-2 font-medium text-ui-error hover:bg-ui-error/10 disabled:opacity-50",
                        disabled: busy(),
                        onclick: move |_| confirming.set(true),
                        "Discard {chosen.len()}"
                    }
                }
            }
            if confirming() && !chosen.is_empty() {
                p { class: "text-sm text-ui-text",
                    "Discard {count_drafts(chosen.len())}? Their photos will be permanently deleted."
                }
                ConfirmDiscard {
                    busy: busy(),
                    on_cancel: move |_| confirming.set(false),
                    on_discard: discard,
                }
            } else if not_ready > 0 && !busy() {
                p { class: "text-sm text-ui-text-muted",
                    "{count_drafts(not_ready)} can't be approved yet. Approving needs suggested details, a name and a usable location."
                }
            }
        }
    }
}

/// A draft that can be approved into the `location` it shows. Once approved it stays in place, so
/// the next draft does not move under a second tap. A draft that becomes ready keeps its height for
/// the same reason.
#[component]
fn DraftRow(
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

    rsx! {
        div {
            class: "relative flex flex-col sm:flex-row sm:items-center gap-3 rounded-lg border border-ui-bg-dim bg-ui-bg-accent p-3 pl-14 has-checked:border-ui-primary",
            if done.is_none() && !handled {
                label {
                    class: "absolute inset-y-0 left-0 flex w-14 cursor-pointer items-center justify-center",
                    input {
                        r#type: "checkbox",
                        class: "size-5 accent-ui-primary",
                        aria_label: format!("Select {}", draft.name.as_deref().unwrap_or("draft without a name")),
                        checked: ticked,
                        disabled: bulk_busy || approving,
                        onchange: move |e| on_tick.call(e.checked()),
                    }
                }
            }
            Link {
                class: "flex flex-1 min-w-0 items-center gap-4 rounded-md hover:opacity-80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ui-secondary",
                to,
                PhotoImage {
                    url: api_client::draft_photo_url(&api_base(), tenant_id, id),
                    alt: "Photo added by {draft.added_by}",
                    class: "size-20 shrink-0 rounded-md object-cover",
                }
                div {
                    class: "min-w-0 space-y-1",
                    div {
                        class: "flex items-center gap-2",
                        p { class: "text-sm font-medium text-ui-text truncate",
                            if let Some(name) = &draft.name { "{name}" } else { "No name yet" }
                        }
                        if draft.is_container {
                            span {
                                class: "shrink-0 rounded-full border border-ui-text-dim px-2 text-xs text-ui-text-muted",
                                "Container"
                            }
                        }
                    }
                    div {
                        class: "min-h-10 space-y-1",
                        match &location {
                            Some(DraftLocationDto::Chosen { name, .. }) => rsx! {
                                p { class: "text-sm text-ui-text truncate", title: "{name}", "Location: {name}" }
                            },
                            Some(DraftLocationDto::Suggested(best)) => rsx! {
                                p { class: "text-sm text-ui-text truncate", title: "{best.name}", "Location: {best.name}" }
                                p { class: "text-xs text-ui-text-muted truncate",
                                    {format!("Suggested · {}", best.reasons.join(" · "))}
                                }
                            },
                            Some(DraftLocationDto::Unavailable) => rsx! {
                                p { class: "text-sm text-ui-error", "Its location is no longer available. Open it to choose another." }
                            },
                            Some(DraftLocationDto::None) if !draft.state.is_unfinished() => rsx! {
                                p { class: "text-sm text-ui-text-muted", "No location" }
                            },
                            Some(DraftLocationDto::None) | None => rsx! {},
                        }
                    }
                    DraftTags { tags: draft.tags.clone(), known: known_tags, room_for_tags }
                    p { class: "text-xs text-ui-text-muted truncate", "Added by {draft.added_by}" }
                    p { class: "font-mono text-xs text-ui-text-muted truncate", "{draft.created}" }
                }
            }
            div {
                class: "flex h-10 shrink-0 items-center sm:w-32 sm:justify-end",
                if let Some(approval) = one_tap {
                    button {
                        r#type: "button",
                        class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2.5 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                        aria_label: format!("Approve {}", draft.name.as_deref().unwrap_or_default()),
                        disabled: approving || bulk_busy,
                        onclick: move |_| approve(approval),
                        if approving { "Approving…" } else { "Approve" }
                    }
                } else if done.is_some() {
                    p { role: "status", class: "text-sm text-ui-text-muted", "Approved" }
                } else if handled {
                    p { class: "text-sm text-ui-text-muted", "Already handled" }
                } else {
                    StateBadge {
                        state: draft.state,
                        retrying: draft.retrying,
                        model_problem: draft.model_problem,
                    }
                }
            }
        }
        match state {
            SaveState::Failed(DraftError::AlreadyHandled(e)) => rsx! {
                p { role: "alert", class: "mt-1 text-sm text-ui-error", "{e}" }
            },
            SaveState::Failed(DraftError::Other(_)) => rsx! {
                p { role: "alert", class: "mt-1 text-sm text-ui-error", "Some edits are not saved. Open the draft to try again." }
            },
            _ => rsx! {},
        }
        if let Some(message) = error().or(bulk_error) {
            p { role: "alert", class: "mt-1 text-sm text-ui-error", "{message}" }
        }
    }
}

#[component]
fn GroupPhotoRow(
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
            class: "flex flex-col sm:flex-row sm:items-center gap-3 rounded-lg border border-ui-bg-dim bg-ui-bg-accent p-3",
            div {
                class: "flex flex-1 min-w-0 items-center gap-4",
                PhotoImage {
                    url: api_client::group_photo_url(&api_base(), tenant_id, id),
                    alt: "Group photo added by {photo.added_by}",
                    class: "size-20 shrink-0 rounded-md object-cover",
                }
                div {
                    class: "min-w-0 space-y-1",
                    p { class: "text-sm font-medium text-ui-text truncate", "Group photo" }
                    p { class: "text-sm text-ui-text-muted",
                        if photo.state == DraftState::Failed {
                            "The things in it could not be found."
                        } else {
                            "Each thing in it will become a draft."
                        }
                    }
                    p { class: "text-xs text-ui-text-muted truncate", "Added by {photo.added_by}" }
                    p { class: "font-mono text-xs text-ui-text-muted truncate", "{photo.created}" }
                }
            }
            div {
                class: "flex shrink-0 flex-wrap items-center gap-3 sm:justify-end",
                if confirming() {
                    ConfirmDiscard {
                        busy: busy(),
                        on_cancel: move |_| {
                            confirming.set(false);
                            error.set(None);
                        },
                        on_discard: discard,
                    }
                } else {
                    StateBadge {
                        state: photo.state,
                        retrying: photo.retrying,
                        model_problem: photo.model_problem,
                    }
                    if photo.state == DraftState::Failed {
                        button {
                            r#type: "button",
                            class: "text-sm font-medium text-ui-primary hover:underline disabled:opacity-50",
                            aria_label: "Retry group photo",
                            disabled: busy(),
                            onclick: retry,
                            if busy() { "Retrying…" } else { "Retry" }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "text-sm font-medium text-ui-error hover:underline",
                        aria_label: "Discard group photo",
                        onclick: move |_| confirming.set(true),
                        "Discard"
                    }
                }
            }
        }
        if let Some(message) = error() {
            p { role: "alert", class: "mt-1 text-sm text-ui-error", "{message}" }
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
            class: if room_for_tags { "flex flex-wrap content-start gap-1 min-h-13" } else { "flex flex-wrap gap-1" },
            aria_label: "Tags",
            for name in tags {
                li {
                    key: "{name}",
                    class: "inline-flex max-w-full items-center gap-1 rounded-full border border-ui-bg-dim bg-ui-bg-dim/50 px-2 py-0.5 text-xs text-ui-text",
                    span { class: "truncate", "{name}" }
                    if is_new(&name) {
                        NewBadge {}
                    }
                }
            }
        }
    }
}

#[component]
fn StateBadge(state: DraftState, retrying: bool, model_problem: Option<ModelProblem>) -> Element {
    const MUTED: &str = "border-ui-text-dim text-ui-text-muted";
    let (label, tone) = match state {
        _ if model_problem.is_some() => ("Waiting", MUTED),
        DraftState::Waiting if retrying => ("Will retry", MUTED),
        DraftState::Waiting => ("Waiting", MUTED),
        DraftState::Processing => ("Processing", "border-ui-secondary text-ui-secondary"),
        DraftState::Ready => ("Ready", "border-ui-success text-ui-success"),
        DraftState::Failed => ("Failed", "border-ui-error text-ui-error"),
    };
    rsx! {
        span {
            class: "shrink-0 rounded-full border px-2 py-0.5 text-xs font-medium {tone}",
            "{label}"
        }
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
