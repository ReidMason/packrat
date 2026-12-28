use dioxus::prelude::*;

use super::add_photos::AddPhotos;
use super::photo_image::PhotoImage;
use super::recent_store::{remember_recent, RecentBrief};
use super::tag_picker::{find, NewBadge};
use crate::api_client::{
    self, AssetDto, DraftApproval, DraftDto, DraftError, DraftLocationDto, DraftState,
    GroupPhotoDto, LocatedDraftDto, ModelProblem, SearchTagsRequest, TagDto,
};
use crate::draft_edits::{DraftEdits, SaveState, SaveTo};
use crate::permissions::CanEditAssets;
use crate::polling::use_polled;
use crate::review::{
    describe_inbox, group_photos_changed, inbox_pace, is_ready, update_rows, InboxContents,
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
        // The menu counts drafts, and splitting a group photo adds some.
        let before = shown_group_photos.replace(group_photos.clone());
        if group_photos_changed(&before, &group_photos) {
            inbox_version += 1;
        }
        Ok(InboxContents { rows, group_photos })
    };
    let polled = use_polled(load, inbox_pace);
    let inbox = polled.loaded;
    let mut approved = use_signal(Vec::<i64>::new);
    let on_approved = move |id| {
        approved.write().push(id);
        inbox_version += 1;
        relocate();
    };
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
                    "Each photo becomes a draft here, shared with everyone who can edit assets in this workspace."
                }
            }

            if can_edit() {
                AddPhotos { tenant_id }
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
                    let approved = approved.read();
                    let left = inbox.unhandled(&approved).count();
                    let any_failed = inbox.any_failed(&approved);
                    let model_problem = inbox.model_problem(&approved);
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
                                        "The model is offline. Waiting drafts will be filled in once it's back, or you can fill them in yourself."
                                    }
                                },
                                Some(ModelProblem::Refused) => rsx! {
                                    p { role: "status", class: "text-sm text-ui-error",
                                        "The model isn't working. Ask whoever hosts Packrat to check its model settings. Waiting drafts will be filled in once it works, or you can fill them in yourself."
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
                            ul {
                                class: "space-y-3",
                                for InboxRow { draft , handled } in rows {
                                    li { key: "draft-{draft.id}",
                                        DraftRow {
                                            location: location_of(draft.id),
                                            known_tags,
                                            draft,
                                            handled,
                                            on_approved,
                                            on_refused: move |_| polled.restart(),
                                        }
                                    }
                                }
                                // Last, where its drafts will appear, so no draft moves when it goes.
                                for photo in group_photos {
                                    li { key: "group-photo-{photo.id}",
                                        GroupPhotoRow { photo, on_changed: move |_| polled.restart() }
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

/// A draft that can be approved into the `location` it shows. Once approved it stays in place, so
/// the next draft does not move under a second tap. A draft that becomes ready keeps its height for
/// the same reason.
#[component]
fn DraftRow(
    draft: DraftDto,
    handled: bool,
    location: Option<DraftLocationDto>,
    known_tags: ReadSignal<Option<Vec<TagDto>>>,
    on_approved: EventHandler<i64>,
    on_refused: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let edits = use_context::<DraftEdits>();

    let (tenant_id, id, revision) = (draft.tenant_id, draft.id, draft.revision);
    let mut sent = use_signal(|| Option::<DraftLocationDto>::None);
    let mut approved = use_signal(|| Option::<AssetDto>::None);
    let mut error = use_signal(|| Option::<String>::None);
    // Room for the tags still to come, so the draft keeps its height when they do.
    let room_for_tags = use_hook(|| draft.state.is_unfinished());

    let state = edits.state(id);
    let approving = sent().is_some() && approved().is_none();
    let location = sent().or(location);
    let one_tap = location
        .clone()
        .filter(|location| {
            (approving || !handled)
                && is_ready(&draft)
                && draft.name.is_some()
                && state == SaveState::Saved
                && location.usable().is_some()
        })
        .filter(|_| approved().is_none());

    let mut approve = move |location: DraftLocationDto| {
        let Some(location_id) = location.usable() else {
            return;
        };
        let to = SaveTo {
            api_base: api_base(),
            token: auth_token(),
            tenant_id,
            draft_id: id,
        };
        let approval = DraftApproval {
            location_id,
            revision,
        };
        sent.set(Some(location));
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
                    remember_recent(recent, asset.tenant_id, asset.id, asset.name.clone());
                    approved.set(Some(asset));
                    on_approved.call(id);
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

    let to = match approved() {
        Some(asset) => Route::AssetDetail {
            tenant_id,
            id: asset.id,
        },
        None => Route::DraftDetail { tenant_id, id },
    };

    rsx! {
        div {
            class: "flex flex-col sm:flex-row sm:items-center gap-3 rounded-lg border border-ui-bg-dim bg-ui-bg-accent p-3",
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
                if let Some(location) = one_tap {
                    button {
                        r#type: "button",
                        class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2.5 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                        aria_label: format!("Approve {}", draft.name.as_deref().unwrap_or_default()),
                        disabled: approving,
                        onclick: move |_| approve(location.clone()),
                        if approving { "Approving…" } else { "Approve" }
                    }
                } else if approved().is_some() {
                    p { role: "status", class: "text-sm text-ui-text-muted", "Approved" }
                } else if handled {
                    p { class: "text-sm text-ui-text-muted", "Already handled" }
                } else {
                    StateBadge {
                        state: if draft.model_problem.is_some() { DraftState::Waiting } else { draft.state },
                        retrying: draft.retrying && draft.model_problem.is_none(),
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
        if let Some(message) = error() {
            p { role: "alert", class: "mt-1 text-sm text-ui-error", "{message}" }
        }
    }
}

/// A photo that is still to be split into drafts.
#[component]
fn GroupPhotoRow(photo: GroupPhotoDto, on_changed: EventHandler<()>) -> Element {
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
            Ok(()) | Err(DraftError::AlreadyHandled(_)) => on_changed.call(()),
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
                    button {
                        r#type: "button",
                        class: "text-sm font-medium text-ui-text-muted hover:underline disabled:opacity-50",
                        disabled: busy(),
                        onclick: move |_| {
                            confirming.set(false);
                            error.set(None);
                        },
                        "Cancel"
                    }
                    button {
                        r#type: "button",
                        class: "rounded-lg bg-ui-error text-ui-bg px-4 py-2 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                        disabled: busy(),
                        onclick: discard,
                        if busy() { "Discarding…" } else { "Discard permanently" }
                    }
                } else {
                    StateBadge {
                        state: if photo.model_problem.is_some() { DraftState::Waiting } else { photo.state },
                        retrying: photo.retrying && photo.model_problem.is_none(),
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
fn StateBadge(state: DraftState, retrying: bool) -> Element {
    let (label, tone) = match state {
        DraftState::Waiting if retrying => ("Will retry", "border-ui-text-dim text-ui-text-muted"),
        DraftState::Waiting => ("Waiting", "border-ui-text-dim text-ui-text-muted"),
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
