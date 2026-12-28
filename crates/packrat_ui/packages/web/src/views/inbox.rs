use dioxus::prelude::*;

use super::add_photos::AddPhotos;
use super::photo_image::PhotoImage;
use super::recent_store::{remember_recent, RecentBrief};
use crate::api_client::{self, AssetDto, DraftDto, DraftError, DraftLocationDto};
use crate::draft_edits::{DraftEdits, SaveState, SaveTo};
use crate::review::{is_ready, InboxVersion};
use crate::uploads::Uploads;
use crate::{CanEditAssets, Route};

#[component]
pub fn Inbox(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let uploads = use_context::<Uploads>();
    let edits = use_context::<DraftEdits>();
    let CanEditAssets(can_edit) = use_context();

    let drafts = use_resource(move || async move {
        let _ = (uploads.batches_ended)();
        edits.settled().await;
        api_client::list_drafts(&api_base(), tenant_id(), auth_token().as_deref()).await
    });

    let mut locations = use_resource(move || async move {
        let _ = (uploads.batches_ended)();
        edits.settled().await;
        api_client::locate_drafts(&api_base(), tenant_id(), auth_token().as_deref()).await
    });
    let mut approved = use_signal(Vec::<i64>::new);
    let InboxVersion(mut inbox_version) = use_context();
    let on_approved = move |id| {
        approved.write().push(id);
        inbox_version += 1;
        locations.restart();
    };
    let location_of = move |id| {
        let locations = locations.read();
        let located = locations.as_ref()?.as_ref().ok()?;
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

            match drafts() {
                None => rsx! {
                    p { class: "text-sm text-ui-text-muted", "Loading…" }
                },
                Some(Err(e)) => rsx! {
                    p { class: "text-sm text-ui-error", "{e}" }
                },
                Some(Ok(drafts)) if drafts.is_empty() => rsx! {
                    p { class: "text-sm text-ui-text-muted",
                        if (uploads.progress)().is_some() { "Drafts will appear here once the photos are uploaded." } else { "The inbox is clear." }
                    }
                },
                Some(Ok(drafts)) => {
                    let left = drafts.iter().filter(|d| !approved.read().contains(&d.id)).count();
                    rsx! {
                        section {
                            class: "space-y-3",
                            p { role: "status", class: "text-sm text-ui-text-muted",
                                match left {
                                    0 => "The inbox is clear.".to_string(),
                                    1 => "1 draft".to_string(),
                                    left => format!("{left} drafts"),
                                }
                            }
                            if let Some(Err(e)) = &*locations.read() {
                                p { role: "alert", class: "text-sm text-ui-error",
                                    "Could not find where the drafts belong. {e} "
                                    button {
                                        r#type: "button",
                                        class: "font-medium text-ui-primary hover:underline",
                                        onclick: move |_| locations.restart(),
                                        "Try again"
                                    }
                                }
                            }
                            ul {
                                class: "space-y-3",
                                for draft in drafts {
                                    li { key: "{draft.id}",
                                        DraftRow {
                                            location: location_of(draft.id),
                                            draft,
                                            on_approved,
                                            on_refused: move |_| locations.restart(),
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
/// the next draft does not move under a second tap.
#[component]
fn DraftRow(
    draft: DraftDto,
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
            is_ready(&draft)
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
                    match &location {
                        None => rsx! {},
                        Some(DraftLocationDto::Chosen { name, .. }) => rsx! {
                            p { class: "text-sm text-ui-text break-words", "Location: {name}" }
                        },
                        Some(DraftLocationDto::Suggested(best)) => rsx! {
                            p { class: "text-sm text-ui-text break-words", "Location: {best.name}" }
                            p { class: "text-xs text-ui-text-muted break-words",
                                {format!("Suggested · {}", best.reasons.join(" · "))}
                            }
                        },
                        Some(DraftLocationDto::Unavailable) => rsx! {
                            p { class: "text-sm text-ui-error", "Its location is no longer available. Open it to choose another." }
                        },
                        Some(DraftLocationDto::None) => rsx! {
                            p { class: "text-sm text-ui-text-muted", "No location" }
                        },
                    }
                    p { class: "text-xs text-ui-text-muted truncate", "Added by {draft.added_by}" }
                    p { class: "font-mono text-xs text-ui-text-muted truncate", "{draft.created}" }
                }
            }
            if let Some(location) = one_tap {
                button {
                    r#type: "button",
                    class: "shrink-0 rounded-lg bg-ui-primary text-ui-bg px-4 py-2.5 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                    aria_label: format!("Approve {}", draft.name.as_deref().unwrap_or_default()),
                    disabled: approving,
                    onclick: move |_| approve(location.clone()),
                    if approving { "Approving…" } else { "Approve" }
                }
            }
            if approved().is_some() {
                p { role: "status", class: "shrink-0 px-4 py-2.5 text-sm text-ui-text-muted", "Approved" }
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
