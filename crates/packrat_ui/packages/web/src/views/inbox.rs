use dioxus::prelude::*;

use super::add_photos::AddPhotos;
use super::photo_image::PhotoImage;
use crate::api_client::{self, DraftDto, DraftError, DraftState};
use crate::draft_edits::DraftEdits;
use crate::polling::use_polled;
use crate::uploads::Uploads;
use crate::{CanEditAssets, Route};

#[component]
pub fn Inbox(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let uploads = use_context::<Uploads>();
    let edits = use_context::<DraftEdits>();
    let CanEditAssets(can_edit) = use_context();

    let load = move || async move {
        let _ = (uploads.batches_ended)();
        edits.settled().await;
        api_client::list_drafts(&api_base(), tenant_id(), auth_token().as_deref())
            .await
            .map_err(DraftError::Other)
    };
    let drafts = use_polled(load, |drafts: &Vec<DraftDto>| {
        drafts.iter().any(|draft| draft.state.is_unfinished())
    })
    .loaded;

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
                        if (uploads.progress)().is_some() { "Drafts will appear here once the photos are uploaded." } else { "No drafts to review." }
                    }
                },
                Some(Ok(drafts)) => rsx! {
                    section {
                        class: "space-y-3",
                        p { class: "text-sm text-ui-text-muted",
                            if drafts.len() == 1 { "1 draft" } else { "{drafts.len()} drafts" }
                        }
                        ul {
                            class: "space-y-3",
                            for draft in drafts {
                                li { key: "{draft.id}", DraftRow { draft } }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn DraftRow(draft: DraftDto) -> Element {
    let api_base = use_context::<Signal<String>>();

    rsx! {
        Link {
            class: "flex items-center gap-4 rounded-lg border border-ui-bg-dim bg-ui-bg-accent p-3 hover:bg-ui-bg-accent/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ui-secondary",
            to: Route::DraftDetail { tenant_id: draft.tenant_id, id: draft.id },
            PhotoImage {
                url: api_client::draft_photo_url(&api_base(), draft.tenant_id, draft.id),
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
                    StateBadge { state: draft.state }
                }
                p { class: "text-xs text-ui-text-muted truncate", "Added by {draft.added_by}" }
                p { class: "font-mono text-xs text-ui-text-muted truncate", "{draft.created}" }
            }
        }
    }
}

#[component]
fn StateBadge(state: DraftState) -> Element {
    let (label, tone) = match state {
        DraftState::Waiting => ("Waiting", "border-ui-bg-dim text-ui-text-muted"),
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
