use dioxus::prelude::*;

use super::photo_image::PhotoImage;
use super::photo_picker::{PhotoPicker, PickedPhoto};
use crate::permissions::CanEditAssets;
use crate::{api_client, photo};

const QUIET_BUTTON: &str = "rounded-lg border border-ui-bg-dim px-4 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-dim disabled:opacity-50";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Showing,
    Picking,
    ConfirmingRemoval,
}

/// Shows an asset's photo, and lets people who can edit assets add, replace or remove it.
#[component]
pub fn AssetPhoto(
    tenant_id: i64,
    asset_id: i64,
    name: String,
    has_photo: bool,
    deleted: bool,
    on_saved: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let CanEditAssets(can_edit) = use_context();

    let mut mode = use_signal(|| Mode::Showing);
    let mut picked = use_signal(|| Option::<PickedPhoto>::None);
    let mut version = use_signal(|| 0u32);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let mut show = move || {
        mode.set(Mode::Showing);
        picked.set(None);
        error.set(None);
    };
    let mut finish = move |result: Result<(), String>| {
        busy.set(false);
        match result {
            Ok(()) => {
                show();
                version += 1;
                on_saved.call(());
            }
            Err(e) => error.set(Some(e)),
        }
    };

    let save = move |_| {
        let Some(chosen) = picked() else { return };
        busy.set(true);
        error.set(None);
        spawn(async move {
            let result = match photo::shrink(&chosen.file).await {
                Ok(photo) => {
                    api_client::set_asset_photo(
                        &api_base(),
                        tenant_id,
                        asset_id,
                        photo,
                        auth_token().as_deref(),
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            finish(result);
        });
    };
    let remove = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            let result = api_client::remove_asset_photo(
                &api_base(),
                tenant_id,
                asset_id,
                auth_token().as_deref(),
            )
            .await;
            finish(result);
        });
    };

    rsx! {
        div {
            class: "space-y-3",
            if has_photo && picked.read().is_none() {
                PhotoImage {
                    url: api_client::asset_photo_url(&api_base(), tenant_id, asset_id),
                    alt: "Photo of {name}",
                    class: "w-full min-h-40 max-h-[70vh] rounded-lg object-contain bg-ui-bg-dim",
                    version,
                }
            }
            if can_edit() && !deleted {
                match mode() {
                    Mode::Showing => rsx! {
                        div {
                            class: "flex gap-4 text-sm font-medium",
                            button {
                                r#type: "button",
                                class: "text-ui-primary hover:underline",
                                onclick: move |_| mode.set(Mode::Picking),
                                if has_photo { "Replace photo" } else { "Add photo" }
                            }
                            if has_photo {
                                button {
                                    r#type: "button",
                                    class: "text-ui-text-muted hover:text-ui-error",
                                    onclick: move |_| mode.set(Mode::ConfirmingRemoval),
                                    "Remove photo"
                                }
                            }
                        }
                    },
                    Mode::Picking => rsx! {
                        PhotoPicker { label: "Choose photo", picked, disabled: busy() }
                        div {
                            class: "flex flex-wrap gap-3",
                            if picked.read().is_some() {
                                button {
                                    r#type: "button",
                                    class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                                    disabled: busy(),
                                    onclick: save,
                                    if busy() { "Saving…" } else { "Save photo" }
                                }
                            }
                            button {
                                r#type: "button",
                                class: QUIET_BUTTON,
                                disabled: busy(),
                                onclick: move |_| show(),
                                "Cancel"
                            }
                        }
                    },
                    Mode::ConfirmingRemoval => rsx! {
                        p { class: "text-sm text-ui-text", "Remove this photo? This cannot be undone." }
                        div {
                            class: "flex flex-wrap gap-3",
                            button {
                                r#type: "button",
                                class: QUIET_BUTTON,
                                disabled: busy(),
                                onclick: move |_| show(),
                                "Cancel"
                            }
                            button {
                                r#type: "button",
                                class: "rounded-lg bg-ui-error text-ui-bg px-4 py-2 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                                disabled: busy(),
                                onclick: remove,
                                if busy() { "Removing…" } else { "Remove permanently" }
                            }
                        }
                    },
                }
            }
            if let Some(e) = error() {
                p { role: "alert", class: "text-sm text-ui-error", "{e}" }
            }
        }
    }
}
