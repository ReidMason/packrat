use dioxus::prelude::*;

use super::add_photos::AddPhotos;
use super::photo_image::PhotoImage;
use super::recent_store::{remember_recent, RecentBrief};
use crate::api_client::{
    self, AssetDto, DraftDto, DraftError, DraftLocationDto, DraftState, LocatedDraftDto,
};
use crate::draft_edits::{DraftEdits, SaveState, SaveTo};
use crate::polling::use_polled;
use crate::review::{is_ready, update_rows, InboxRow, InboxVersion};
use crate::uploads::Uploads;
use crate::{CanEditAssets, Route};

#[component]
pub fn Inbox(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let uploads = use_context::<Uploads>();
    let edits = use_context::<DraftEdits>();
    let CanEditAssets(can_edit) = use_context();

    let mut locations = use_signal(|| None);
    let mut locating = use_signal(|| 0);
    let locate = move || async move {
        let this_time = *locating.peek() + 1;
        locating.set(this_time);
        let located =
            api_client::locate_drafts(&api_base(), tenant_id(), auth_token().as_deref()).await;
        // An approval since then may have changed the best locations.
        if *locating.peek() == this_time {
            locations.set(Some(located));
        }
    };
    let relocate = move || {
        spawn(locate());
    };

    let mut shown = use_signal(Vec::<InboxRow>::new);
    let load = move || async move {
        let _ = (uploads.batches_ended)();
        edits.settled().await;
        let newest = api_client::list_drafts(&api_base(), tenant_id(), auth_token().as_deref())
            .await
            .map_err(DraftError::Other)?;
        locate().await;
        let mut rows = shown.take();
        rows.retain(|row| row.draft.tenant_id == tenant_id());
        let rows = update_rows(&rows, newest);
        shown.set(rows.clone());
        Ok(rows)
    };
    let polled = use_polled(load, |rows: &Vec<InboxRow>| {
        rows.iter()
            .any(|row| !row.handled && row.draft.state.is_unfinished())
    });
    let rows = polled.loaded;
    let mut approved = use_signal(Vec::<i64>::new);
    let InboxVersion(mut inbox_version) = use_context();
    let on_approved = move |id| {
        approved.write().push(id);
        inbox_version += 1;
        relocate();
    };
    let location_of = move |id| {
        let locations = locations.read();
        let located: &Vec<LocatedDraftDto> = locations.as_ref()?.as_ref().ok()?;
        let found = located.iter().find(|located| located.draft_id == id)?;
        Some(found.location.clone())
    };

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

            match rows() {
                None => rsx! {
                    p { class: "text-sm text-ui-text-muted", "Loading…" }
                },
                Some(Err(DraftError::AlreadyHandled(e) | DraftError::Other(e))) => rsx! {
                    p { class: "text-sm text-ui-error", "{e}" }
                },
                Some(Ok(rows)) if rows.is_empty() => rsx! {
                    p { class: "text-sm text-ui-text-muted",
                        if (uploads.progress)().is_some() { "Drafts will appear here once the photos are uploaded." } else { "The inbox is clear." }
                    }
                },
                Some(Ok(rows)) => {
                    let unhandled: Vec<_> = rows
                        .iter()
                        .filter(|row| !row.handled && !approved.read().contains(&row.draft.id))
                        .collect();
                    let left = unhandled.len();
                    let any_failed = unhandled
                        .iter()
                        .any(|row| row.draft.state == DraftState::Failed);
                    rsx! {
                        section {
                            class: "space-y-3",
                            div {
                                class: "flex flex-wrap items-center justify-between gap-x-4",
                                p { role: "status", class: "text-sm text-ui-text-muted",
                                    match left {
                                        0 => "The inbox is clear.".to_string(),
                                        1 => "1 draft".to_string(),
                                        left => format!("{left} drafts"),
                                    }
                                }
                                if any_failed {
                                    RetryFailed { tenant_id: tenant_id(), on_retried: move |_| polled.restart() }
                                }
                            }
                            if let Some(Err(e)) = &*locations.read() {
                                p { role: "alert", class: "text-sm text-ui-error",
                                    "Could not find where the drafts belong. {e} "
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
                                    li { key: "{draft.id}",
                                        DraftRow {
                                            location: location_of(draft.id),
                                            draft,
                                            handled,
                                            on_approved,
                                            on_refused: move |_| relocate(),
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
            api_client::retry_failed_drafts(&api_base(), tenant_id, auth_token().as_deref()).await;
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
    on_approved: EventHandler<i64>,
    on_refused: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let edits = use_context::<DraftEdits>();

    let (tenant_id, id) = (draft.tenant_id, draft.id);
    let mut sent = use_signal(|| Option::<DraftLocationDto>::None);
    let mut approved = use_signal(|| Option::<AssetDto>::None);
    let mut error = use_signal(|| Option::<String>::None);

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
        sent.set(Some(location));
        error.set(None);
        spawn(async move {
            let done = api_client::approve_draft(
                &to.api_base,
                tenant_id,
                id,
                location_id,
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
                    p { class: "text-sm font-medium text-ui-text truncate",
                        if let Some(name) = &draft.name { "{name}" } else { "No name yet" }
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
                    StateBadge { state: draft.state, retrying: draft.retrying }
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
