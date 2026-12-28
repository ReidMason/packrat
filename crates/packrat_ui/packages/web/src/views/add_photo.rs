use dioxus::html::FileData;
use dioxus::prelude::*;

use crate::{api_client, photo, Route};

const BUTTON: &str = "items-center rounded-lg px-4 py-2.5 text-sm font-medium cursor-pointer focus-within:ring-2 focus-within:ring-ui-secondary has-disabled:opacity-50 has-disabled:cursor-default";

/// Turns a photo into a draft and opens it.
#[component]
pub fn AddPhoto(tenant_id: i64) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let navigator = use_navigator();

    let mut busy = use_signal(|| false);
    let mut failed = use_signal(|| Option::<(FileData, String)>::None);

    let mut upload = move |file: FileData| {
        if busy() {
            return;
        }
        let base = api_base();
        let token = auth_token();
        busy.set(true);
        failed.set(None);
        spawn(async move {
            let added = match photo::shrink(&file).await {
                Ok(photo) => api_client::add_draft(&base, tenant_id, photo, token.as_deref()).await,
                Err(e) => Err(e),
            };
            busy.set(false);
            match added {
                Ok(draft) => {
                    navigator.push(Route::DraftDetail {
                        tenant_id: draft.tenant_id,
                        id: draft.id,
                    });
                }
                Err(e) => failed.set(Some((file, e))),
            }
        });
    };
    let on_choose = move |evt: FormEvent| {
        if let Some(file) = evt.files().into_iter().next() {
            upload(file);
        }
    };

    rsx! {
        div {
            class: "space-y-3",
            div {
                class: "flex flex-wrap gap-3",
                label {
                    class: "hidden pointer-coarse:inline-flex bg-ui-primary text-ui-bg hover:opacity-90 {BUTTON}",
                    "Take photo"
                    input {
                        class: "sr-only",
                        r#type: "file",
                        accept: "image/*",
                        capture: "environment",
                        disabled: busy(),
                        onchange: on_choose,
                    }
                }
                label {
                    class: "inline-flex border border-ui-primary text-ui-primary hover:bg-ui-primary/10 {BUTTON}",
                    "Choose photo"
                    input {
                        class: "sr-only",
                        r#type: "file",
                        accept: "image/*",
                        disabled: busy(),
                        onchange: on_choose,
                    }
                }
            }
            div {
                role: "status",
                if busy() {
                    p { class: "text-sm text-ui-text-muted", "Uploading photo…" }
                }
            }
            if let Some((file, message)) = failed() {
                div {
                    role: "alert",
                    class: "flex flex-wrap items-center gap-3",
                    p { class: "text-sm text-ui-error", "{message}" }
                    button {
                        r#type: "button",
                        class: "text-sm font-medium text-ui-primary hover:underline",
                        onclick: move |_| upload(file.clone()),
                        "Try again"
                    }
                }
            }
        }
    }
}
