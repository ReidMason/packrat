use dioxus::prelude::*;

use super::photo_image::PhotoImage;
use crate::api_client;
use crate::Route;

#[component]
pub fn DraftDetail(tenant_id: ReadSignal<i64>, id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let draft = use_resource(move || async move {
        api_client::get_draft(&api_base(), tenant_id(), id(), auth_token().as_deref()).await
    });

    rsx! {
        div {
            class: "max-w-2xl mx-auto px-4 py-8 space-y-6",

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
                    section {
                        class: "rounded-xl border border-ui-bg-dim bg-ui-bg-accent p-5 space-y-4",
                        h1 { class: "text-2xl font-semibold text-ui-text tracking-tight", "Draft" }
                        PhotoImage {
                            url: api_client::draft_photo_url(&api_base(), draft.tenant_id, draft.id),
                            alt: "Photo added by {draft.added_by}",
                            class: "w-full min-h-40 max-h-[70vh] rounded-lg object-contain bg-ui-bg-dim",
                        }
                        dl {
                            class: "grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-sm text-ui-text-muted",
                            dt { "Location" }
                            dd { class: "min-w-0 break-words",
                                match draft.location_id {
                                    Some(location_id) => rsx! {
                                        DraftLocation { tenant_id: draft.tenant_id, location_id }
                                    },
                                    None => rsx! { "Not chosen" },
                                }
                            }
                            dt { "Added by" }
                            dd { class: "min-w-0 break-words", "{draft.added_by}" }
                            dt { "Created" }
                            dd { class: "min-w-0 break-words font-mono text-xs", "{draft.created}" }
                        }
                        DiscardDraft { tenant_id: draft.tenant_id, id: draft.id }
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
fn DraftLocation(tenant_id: ReadSignal<i64>, location_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let location = use_resource(move || async move {
        api_client::get_asset(
            &api_base(),
            tenant_id(),
            location_id(),
            auth_token().as_deref(),
        )
        .await
    });

    match location() {
        None => rsx! { "Loading…" },
        Some(Err(e)) => rsx! {
            span { class: "text-ui-error", "{e}" }
        },
        Some(Ok(location)) => rsx! {
            Link {
                class: "font-medium text-ui-primary hover:underline",
                to: Route::AssetDetail { tenant_id: location.tenant_id, id: location.id },
                "{location.name}"
            }
        },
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
