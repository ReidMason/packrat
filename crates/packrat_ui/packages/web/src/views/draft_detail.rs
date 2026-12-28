use dioxus::prelude::*;

use super::photo_image::PhotoImage;
use super::recent_store::{remember_recent, RecentBrief};
use super::tag_picker::{unfinished_tag, TagPicker};
use crate::api_client::{self, DraftChanges, DraftDto, DraftError, DraftState};
use crate::draft_edits::{DraftEdits, SaveState, SaveTo};
use crate::polling::{use_polled, Polled};
use crate::Route;

const FIELD: &str = "bg-ui-bg-dim border border-ui-bg-dim rounded-lg px-3 py-2.5 text-ui-text placeholder:text-ui-text-dim focus:outline-none focus:ring-2 focus:ring-ui-secondary disabled:opacity-50";

#[component]
pub fn DraftDetail(tenant_id: ReadSignal<i64>, id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let edits = use_context::<DraftEdits>();

    let load = move || async move {
        // Edits may still be on their way from an earlier visit.
        edits.settled().await;
        api_client::get_draft(&api_base(), tenant_id(), id(), auth_token().as_deref()).await
    };
    let Polled {
        loaded: draft,
        gone,
    } = use_polled(load, |draft: &DraftDto| draft.state.is_unfinished());

    rsx! {
        div {
            class: "max-w-5xl mx-auto px-4 py-8 space-y-6",

            Link {
                class: "inline-block text-sm font-medium text-ui-primary hover:underline",
                to: Route::Inbox { tenant_id: tenant_id() },
                "← Inbox"
            }

            match draft() {
                Some(Err(e)) => rsx! {
                    p { class: "text-sm text-ui-error", "{e}" }
                },
                Some(Ok(draft)) if draft.id == id() => rsx! {
                    div {
                        class: "grid gap-6 lg:grid-cols-2 lg:items-start",
                        PhotoImage {
                            url: api_client::draft_photo_url(&api_base(), draft.tenant_id, draft.id),
                            alt: "Photo added by {draft.added_by}",
                            class: "w-full min-h-40 max-h-[45vh] lg:max-h-[80vh] rounded-xl object-contain bg-ui-bg-dim lg:sticky lg:top-8",
                        }
                        section {
                            class: "min-w-0 rounded-xl border border-ui-bg-dim bg-ui-bg-accent p-5 space-y-5",
                            div {
                                class: "space-y-1",
                                h1 { class: "text-2xl font-semibold text-ui-text tracking-tight", "Draft" }
                                p { class: "text-sm text-ui-text-muted break-words", "Added by {draft.added_by}" }
                                div {
                                    role: "status",
                                    class: "text-sm",
                                    if let Some(message) = gone() {
                                        p { class: "text-ui-error", "{message}" }
                                    } else {
                                        SuggestionStatus { state: draft.state }
                                    }
                                }
                            }
                            DraftEditor { draft: draft.clone() }
                            DiscardDraft { tenant_id: draft.tenant_id, id: draft.id }
                        }
                    }
                },
                _ => rsx! {
                    p { class: "text-sm text-ui-text-muted", "Loading…" }
                },
            }
        }
    }
}

#[component]
fn SuggestionStatus(state: DraftState) -> Element {
    let message = match state {
        DraftState::Waiting => {
            "Waiting for suggested details. You can fill it in yourself in the meantime."
        }
        DraftState::Processing => {
            "Getting suggested details. Anything you fill in yourself is kept."
        }
        DraftState::Failed => "Details could not be suggested. Fill them in yourself.",
        DraftState::Ready => return rsx! {},
    };
    rsx! {
        p { class: "text-ui-text-muted", "{message}" }
    }
}

/// Edits show over `draft`, so passing a newer `draft` updates only the untouched fields.
#[component]
fn DraftEditor(draft: DraftDto) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let edits = use_context::<DraftEdits>();
    let navigator = use_navigator();

    let (tenant_id, id) = (draft.tenant_id, draft.id);
    let mut local = use_signal(|| edits.unsaved(id));
    let tag_text = use_signal(String::new);
    let mut approving = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let mut containers = use_resource(move || async move {
        let mut assets =
            api_client::list_assets(&api_base(), tenant_id, auth_token().as_deref()).await?;
        assets.retain(|asset| asset.is_container);
        Ok::<_, String>(assets)
    });

    let change = use_callback(move |changes: DraftChanges| {
        let earlier = local.take();
        local.set(earlier.then(changes.clone()));
        let to = SaveTo {
            api_base: api_base(),
            token: auth_token(),
            tenant_id,
            draft_id: id,
        };
        edits.save(to, changes);
        error.set(None);
    });

    let shown = draft.with(local());
    let name = shown.name.unwrap_or_default();
    let description = shown.description.unwrap_or_default();
    let location_id = shown.location_id;
    let state = edits.state(id);
    let handled = matches!(state, SaveState::Failed(DraftError::AlreadyHandled(_)));
    let disabled = approving() || handled;

    let approve = {
        let unnamed = name.trim().is_empty();
        move |_| {
            if unnamed {
                error.set(Some("Name is required.".into()));
                return;
            }
            if let Some(message) = unfinished_tag(&tag_text()) {
                error.set(Some(message));
                return;
            }
            let base = api_base();
            let token = auth_token();
            approving.set(true);
            error.set(None);
            spawn(async move {
                let approved = match edits.finish(id).await {
                    Ok(()) => {
                        api_client::approve_draft(&base, tenant_id, id, token.as_deref()).await
                    }
                    Err(e) => Err(e),
                };
                approving.set(false);
                match approved {
                    Ok(asset) => {
                        remember_recent(recent, asset.tenant_id, asset.id, asset.name.clone());
                        navigator.replace(Route::AssetDetail {
                            tenant_id: asset.tenant_id,
                            id: asset.id,
                        });
                    }
                    Err(e) => {
                        error.set(Some(e));
                        // The location may be why it failed.
                        containers.restart();
                    }
                }
            });
        }
    };

    rsx! {
        div {
            class: "space-y-5",

            label {
                class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                span { "Name" }
                input {
                    class: FIELD,
                    placeholder: "e.g. Canon R5",
                    disabled,
                    value: "{name}",
                    oninput: move |e| {
                        change
                            .call(DraftChanges {
                                name: Some(e.value()),
                                ..Default::default()
                            })
                    },
                }
            }

            label {
                class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                span { "Description (optional)" }
                textarea {
                    class: FIELD,
                    rows: 3,
                    disabled,
                    value: "{description}",
                    oninput: move |e| {
                        change
                            .call(DraftChanges {
                                description: Some(e.value()),
                                ..Default::default()
                            })
                    },
                }
            }

            div {
                class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                span { "Tags (optional)" }
                TagPicker {
                    tenant_id,
                    tags: shown.tags,
                    text: tag_text,
                    on_change: move |tags| {
                        change
                            .call(DraftChanges {
                                tags: Some(tags),
                                ..Default::default()
                            })
                    },
                    disabled,
                }
            }

            div {
                class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                span { "Location (optional)" }
                match containers() {
                    None => rsx! {
                        p { class: "text-sm text-ui-text-dim", "Loading containers…" }
                    },
                    Some(Err(e)) => rsx! {
                        p { class: "text-sm text-ui-error", "{e}" }
                    },
                    Some(Ok(list)) => {
                        let unusable = location_id
                            .filter(|id| !list.iter().any(|container| container.id == *id));
                        rsx! {
                            select {
                                aria_label: "Location",
                                class: FIELD,
                                disabled,
                                onchange: move |e| {
                                    change
                                        .call(DraftChanges {
                                            location_id: Some(e.value().parse().ok()),
                                            ..Default::default()
                                        })
                                },
                                option { value: "", selected: location_id.is_none(), "— None (top level) —" }
                                if let Some(unusable) = unusable {
                                    option {
                                        value: "{unusable}",
                                        disabled: true,
                                        selected: true,
                                        "— No longer available —"
                                    }
                                }
                                for container in list {
                                    option {
                                        key: "{container.id}",
                                        value: "{container.id}",
                                        selected: location_id == Some(container.id),
                                        "{container.name}"
                                    }
                                }
                            }
                            if unusable.is_some() {
                                p { class: "text-sm text-ui-error",
                                    "The chosen location was removed or is no longer a container. Choose another."
                                }
                            }
                        }
                    }
                }
            }

            label {
                class: "flex items-start gap-3 text-sm text-ui-text",
                input {
                    r#type: "checkbox",
                    class: "mt-1 accent-ui-primary",
                    disabled,
                    checked: shown.is_container,
                    onchange: move |e| {
                        change
                            .call(DraftChanges {
                                is_container: Some(e.checked()),
                                ..Default::default()
                            })
                    },
                }
                span {
                    class: "flex flex-col",
                    "This is a container"
                    span { class: "text-xs text-ui-text-muted", "Other assets can be stored in it." }
                }
            }

            div {
                class: "flex flex-wrap items-center gap-x-4 gap-y-2",
                button {
                    r#type: "button",
                    class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2.5 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                    disabled,
                    onclick: approve,
                    if approving() { "Approving…" } else { "Approve" }
                }
                div {
                    role: "status",
                    class: "min-w-0 text-sm text-ui-text-muted",
                    match state {
                        SaveState::Saved => rsx! { "Edits are saved as you make them." },
                        SaveState::Saving => rsx! { "Saving…" },
                        SaveState::Failed(DraftError::AlreadyHandled(e)) => rsx! {
                            p { class: "text-ui-error", "{e}" }
                        },
                        SaveState::Failed(DraftError::Other(e)) => rsx! {
                            p { class: "text-ui-error", "Not saved. {e}" }
                            button {
                                r#type: "button",
                                class: "font-medium text-ui-primary hover:underline",
                                onclick: move |_| edits.retry(id),
                                "Try again"
                            }
                        },
                    }
                }
            }

            if let Some(message) = error() {
                p { role: "alert", class: "text-sm text-ui-error", "{message}" }
            }
        }
    }
}

#[component]
fn DiscardDraft(tenant_id: i64, id: i64) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let navigator = use_navigator();

    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let discard = move |_| {
        let base = api_base();
        let token = auth_token();
        busy.set(true);
        error.set(None);
        spawn(async move {
            let discarded = api_client::discard_draft(&base, tenant_id, id, token.as_deref()).await;
            busy.set(false);
            match discarded {
                Ok(()) => {
                    navigator.replace(Route::Inbox { tenant_id });
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    rsx! {
        div {
            class: "pt-4 border-t border-ui-bg-dim space-y-4",
            if confirming() {
                p { class: "text-sm text-ui-text",
                    "Discard this draft? Its photo will be permanently deleted."
                }
                div {
                    class: "flex flex-wrap gap-3",
                    button {
                        r#type: "button",
                        class: "rounded-lg border border-ui-bg-dim px-4 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-dim",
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
                }
            } else {
                button {
                    r#type: "button",
                    class: "rounded-lg border border-ui-error/60 bg-ui-bg-dim/40 px-4 py-2.5 text-sm font-medium text-ui-error hover:bg-ui-error/10",
                    onclick: move |_| confirming.set(true),
                    "Discard draft"
                }
            }
            if let Some(message) = error() {
                p { role: "alert", class: "text-sm text-ui-error", "{message}" }
            }
        }
    }
}
