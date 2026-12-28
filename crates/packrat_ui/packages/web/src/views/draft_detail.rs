use dioxus::prelude::*;

use super::confirm_discard::ConfirmDiscard;
use super::location_picker::{LocationChoice, LocationPicker};
use super::photo_image::PhotoImage;
use super::recent_store::{remember_recent, RecentBrief};
use super::tag_picker::{unfinished_tag, TagPicker};
use crate::api_client::{
    self, DraftApproval, DraftChanges, DraftDto, DraftError, DraftState, ModelProblem,
};
use crate::draft_edits::{DraftEdits, SaveState, SaveTo};
use crate::polling::{use_polled, Polled};
use crate::{review, Route};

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
    let polled = use_polled(load, review::pace);
    let Polled {
        loaded: draft,
        gone,
        ..
    } = polled;

    // The draft being approved or discarded here, which is not news when it is then gone.
    let handling = use_signal(|| Option::<i64>::None);
    use_effect(move || {
        let (Some(message), Some(Ok(draft))) = (gone(), draft()) else {
            return;
        };
        if handling() != Some(draft.id) {
            let to = SaveTo {
                api_base: api_base.peek().clone(),
                token: auth_token.peek().clone(),
                tenant_id: draft.tenant_id,
                draft_id: draft.id,
            };
            edits.already_handled(to, message);
        }
    });

    rsx! {
        div {
            class: "max-w-5xl mx-auto px-4 py-8 space-y-6",

            Link {
                class: "inline-block text-sm font-medium text-ui-primary hover:underline",
                to: Route::Inbox { tenant_id: tenant_id() },
                "← Inbox"
            }

            match draft() {
                Some(Err(DraftError::AlreadyHandled(e))) => rsx! {
                    p { class: "text-sm text-ui-error", "{e}" }
                    NextDraft { tenant_id: tenant_id(), id: id() }
                },
                Some(Err(DraftError::Other(e))) => rsx! {
                    p { class: "text-sm text-ui-error", "{e}" }
                },
                Some(Ok(draft)) if draft.id == id() => rsx! {
                    div {
                        class: "grid gap-6 lg:grid-cols-2 lg:items-start",
                        DraftPhoto { key: "{draft.id}", draft: draft.clone() }
                        section {
                            class: "min-w-0 rounded-xl border border-ui-bg-dim bg-ui-bg-accent p-5 space-y-5",
                            div {
                                class: "space-y-1",
                                h1 { class: "text-2xl font-semibold text-ui-text tracking-tight", "Draft" }
                                p { class: "text-sm text-ui-text-muted break-words", "Added by {draft.added_by}" }
                                if gone().is_none() {
                                    SuggestionStatus { draft: draft.clone(), on_retried: move |_| polled.restart() }
                                }
                            }
                            DraftEditor { draft: draft.clone(), handling, on_refused: move |_| polled.restart() }
                            DiscardDraft { tenant_id: draft.tenant_id, id: draft.id, handling }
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
fn DraftPhoto(draft: DraftDto) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let edits = use_context::<DraftEdits>();

    let (tenant_id, id) = (draft.tenant_id, draft.id);
    let mut version = use_signal(|| 0);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let rotate = move |_| async move {
        let to = SaveTo {
            api_base: api_base(),
            token: auth_token(),
            tenant_id,
            draft_id: id,
        };
        busy.set(true);
        error.set(None);
        let rotated =
            api_client::rotate_draft_photo(&to.api_base, tenant_id, id, to.token.as_deref()).await;
        busy.set(false);
        match rotated {
            Ok(()) => version += 1,
            Err(DraftError::AlreadyHandled(message)) => edits.already_handled(to, message),
            Err(DraftError::Other(message)) => {
                error.set(Some(message));
                version += 1;
            }
        }
    };
    let handled = matches!(
        edits.state(id),
        SaveState::Failed(DraftError::AlreadyHandled(_))
    );

    rsx! {
        div {
            class: "space-y-3 lg:sticky lg:top-8",
            PhotoImage {
                url: api_client::draft_photo_url(&api_base(), tenant_id, id),
                alt: "Photo added by {draft.added_by}",
                class: "w-full min-h-40 max-h-[45vh] lg:max-h-[80vh] rounded-xl object-contain bg-ui-bg-dim",
                version,
            }
            if !handled {
                button {
                    r#type: "button",
                    class: "rounded-lg border border-ui-bg-dim px-4 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-dim disabled:opacity-50",
                    disabled: busy(),
                    onclick: rotate,
                    if busy() { "Rotating…" } else { "Rotate" }
                }
            }
            if let Some(message) = error() {
                p { role: "alert", class: "text-sm text-ui-error", "{message}" }
            }
        }
    }
}

#[component]
fn SuggestionStatus(draft: DraftDto, on_retried: EventHandler<()>) -> Element {
    let edits = use_context::<DraftEdits>();
    let handled = matches!(
        edits.state(draft.id),
        SaveState::Failed(DraftError::AlreadyHandled(_))
    );
    let message = match draft.state {
        DraftState::Waiting | DraftState::Processing
            if draft.model_problem == Some(ModelProblem::Unreachable) =>
        {
            "The model is offline. This draft will be filled in once it's back, or you can fill it in yourself."
        }
        DraftState::Waiting | DraftState::Processing
            if draft.model_problem == Some(ModelProblem::Refused) =>
        {
            "The model isn't working. Ask whoever hosts Packrat to check its model settings. This draft will be filled in once it works, or you can fill it in yourself."
        }
        DraftState::Waiting if draft.retrying => {
            "Details could not be suggested yet. Packrat will try again later. You can fill it in yourself in the meantime."
        }
        DraftState::Waiting => {
            "Waiting for suggested details. You can fill it in yourself in the meantime."
        }
        DraftState::Processing => {
            "Getting suggested details. Anything you fill in yourself is kept."
        }
        DraftState::Failed => "Details could not be suggested. Fill them in yourself, or try again.",
        DraftState::Ready => "",
    };
    rsx! {
        p { role: "status", class: "text-sm text-ui-text-muted", "{message}" }
        if draft.state == DraftState::Failed && !handled {
            RetryDraft { tenant_id: draft.tenant_id, id: draft.id, on_retried }
        }
    }
}

#[component]
fn RetryDraft(tenant_id: i64, id: i64, on_retried: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let edits = use_context::<DraftEdits>();

    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let retry = move |_| async move {
        let to = SaveTo {
            api_base: api_base(),
            token: auth_token(),
            tenant_id,
            draft_id: id,
        };
        busy.set(true);
        error.set(None);
        let retried =
            api_client::retry_draft(&to.api_base, tenant_id, id, to.token.as_deref()).await;
        busy.set(false);
        match retried {
            Ok(()) => on_retried.call(()),
            Err(DraftError::AlreadyHandled(message)) => edits.already_handled(to, message),
            Err(DraftError::Other(message)) => error.set(Some(message)),
        }
    };

    rsx! {
        button {
            r#type: "button",
            class: "text-sm font-medium text-ui-primary hover:underline disabled:opacity-50",
            disabled: busy(),
            onclick: retry,
            if busy() { "Retrying…" } else { "Retry" }
        }
        if let Some(message) = error() {
            p { role: "alert", class: "text-sm text-ui-error", "{message}" }
        }
    }
}

/// Edits show over `draft` until it includes them. `on_refused` asks for a newer `draft`, as the
/// one approved may be out of date.
#[component]
fn DraftEditor(
    draft: ReadSignal<DraftDto>,
    handling: Signal<Option<i64>>,
    on_refused: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let edits = use_context::<DraftEdits>();
    let navigator = use_navigator();

    let (tenant_id, id) = (draft.peek().tenant_id, draft.peek().id);
    let tag_text = use_signal(String::new);
    let mut approving = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    // Following a suggestion is not a choice, so it is never saved with the draft.
    let mut suggested = use_signal(|| Option::<i64>::None);
    let mut ranking = use_signal(|| true);
    let mut picker_version = use_signal(|| 0);

    let save_to = move || SaveTo {
        api_base: api_base(),
        token: auth_token(),
        tenant_id,
        draft_id: id,
    };
    let change = use_callback(move |changes: DraftChanges| {
        edits.save(save_to(), changes);
        error.set(None);
    });

    let shown = use_memo(move || edits.over(draft()));
    let name = use_memo(move || shown().name.unwrap_or_default());
    let description = use_memo(move || shown().description.unwrap_or_default());
    let tags = use_memo(move || shown().tags);
    let location = use_memo(move || {
        if shown.read().has_chosen_location() {
            LocationChoice::Picked(shown().location_id)
        } else {
            LocationChoice::Suggested(suggested())
        }
    });

    let state = edits.state(id);
    let handled = matches!(state, SaveState::Failed(DraftError::AlreadyHandled(_)));
    let disabled = approving() || handled;
    let finding_location = ranking() && matches!(location(), LocationChoice::Suggested(_));

    let approve = move |_| {
        if name().trim().is_empty() {
            error.set(Some("Name is required.".into()));
            return;
        }
        if let Some(message) = unfinished_tag(&tag_text()) {
            error.set(Some(message));
            return;
        }
        let to = save_to();
        let location_id = location().id();
        let shown_revision = draft.peek().revision;
        approving.set(true);
        handling.set(Some(id));
        error.set(None);
        spawn(async move {
            let (base, token) = (to.api_base.clone(), to.token.clone());
            let approved = match edits.finish(id).await {
                Ok(()) => {
                    let approval = DraftApproval {
                        location_id,
                        revision: edits.seen(id, shown_revision),
                    };
                    api_client::approve_draft(&base, tenant_id, id, approval, token.as_deref())
                        .await
                }
                Err(e) => Err(e),
            };
            match approved {
                Ok(asset) => {
                    remember_recent(recent, asset.tenant_id, asset.id, asset.name);
                    navigator.replace(review::after(&base, tenant_id, id, token.as_deref()).await);
                    edits.abandon(id);
                }
                Err(DraftError::AlreadyHandled(message)) => {
                    edits.already_handled(to, message);
                    approving.set(false);
                }
                Err(DraftError::Other(message)) => {
                    error.set(Some(message));
                    approving.set(false);
                    handling.set(None);
                    // The location may be why it failed.
                    picker_version += 1;
                    on_refused.call(());
                }
            }
        });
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
                    tags: tags(),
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

            LocationPicker {
                tenant_id,
                name,
                description,
                tags,
                choice: location,
                on_change: move |choice| match choice {
                    LocationChoice::Suggested(best) => suggested.set(best),
                    LocationChoice::Picked(picked) => {
                        change
                            .call(DraftChanges {
                                location_id: Some(picked),
                                ..Default::default()
                            })
                    }
                },
                on_waiting: move |waiting| ranking.set(waiting),
                refresh: picker_version,
                disabled,
            }

            label {
                class: "flex items-start gap-3 text-sm text-ui-text",
                input {
                    r#type: "checkbox",
                    class: "mt-1 accent-ui-primary",
                    disabled,
                    checked: shown().is_container,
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
                    disabled: disabled || finding_location,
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
                            NextDraft { tenant_id, id }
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

/// Moves on from a draft that someone else has handled.
#[component]
fn NextDraft(tenant_id: i64, id: i64) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let navigator = use_navigator();

    rsx! {
        button {
            r#type: "button",
            class: "text-sm font-medium text-ui-primary hover:underline",
            onclick: move |_| async move {
                let next = review::after(&api_base(), tenant_id, id, auth_token().as_deref()).await;
                navigator.replace(next);
            },
            "Next draft"
        }
    }
}

#[component]
fn DiscardDraft(tenant_id: i64, id: i64, handling: Signal<Option<i64>>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let edits = use_context::<DraftEdits>();
    let navigator = use_navigator();

    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let discard = move |_| {
        let base = api_base();
        let token = auth_token();
        busy.set(true);
        handling.set(Some(id));
        error.set(None);
        spawn(async move {
            match api_client::discard_draft(&base, tenant_id, id, token.as_deref()).await {
                Ok(()) => {
                    navigator.replace(review::after(&base, tenant_id, id, token.as_deref()).await);
                    edits.abandon(id);
                }
                Err(DraftError::AlreadyHandled(message)) => {
                    let to = SaveTo {
                        api_base: base,
                        token,
                        tenant_id,
                        draft_id: id,
                    };
                    edits.already_handled(to, message);
                }
                Err(DraftError::Other(message)) => {
                    error.set(Some(message));
                    busy.set(false);
                    handling.set(None);
                }
            }
        });
    };

    if matches!(
        edits.state(id),
        SaveState::Failed(DraftError::AlreadyHandled(_))
    ) {
        return rsx! {};
    }

    rsx! {
        div {
            class: "pt-4 border-t border-ui-bg-dim space-y-4",
            if confirming() {
                p { class: "text-sm text-ui-text",
                    "Discard this draft? Its photo will be permanently deleted."
                }
                ConfirmDiscard {
                    busy: busy(),
                    on_cancel: move |_| {
                        confirming.set(false);
                        error.set(None);
                    },
                    on_discard: discard,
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
