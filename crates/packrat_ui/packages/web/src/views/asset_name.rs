use dioxus::prelude::*;
use ui::{Alert, Button, ButtonSize, ButtonVariant, CONTROL};

use crate::api_client::{self, AssetDto, UpdateAssetRequest};

/// An asset's name as the page heading, which a person can edit in place.
#[component]
pub fn AssetName(asset: AssetDto, can_change: bool, on_saved: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut draft = use_signal(|| Option::<String>::None);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let (tenant_id, id) = (asset.tenant_id, asset.id);
    let current = asset.name.clone();
    let save = move |e: FormEvent| {
        e.prevent_default();
        let Some(name) = draft().map(|text| text.trim().to_string()) else {
            return;
        };
        if name.is_empty() || busy() {
            return;
        }
        error.set(None);
        if name == current {
            draft.set(None);
            return;
        }
        busy.set(true);
        spawn(async move {
            let changes = UpdateAssetRequest {
                name: Some(name),
                ..Default::default()
            };
            let token = auth_token();
            match api_client::update_asset(&api_base(), tenant_id, id, &changes, token.as_deref())
                .await
            {
                Ok(()) => {
                    draft.set(None);
                    on_saved.call(());
                }
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };

    rsx! {
        if let Some(text) = draft() {
            form {
                class: "grid gap-3",
                onsubmit: save,
                input {
                    class: CONTROL,
                    aria_label: "Name",
                    disabled: busy(),
                    value: "{text}",
                    onmounted: move |e| async move {
                        let _ = e.set_focus(true).await;
                    },
                    oninput: move |e| draft.set(Some(e.value())),
                }
                div {
                    class: "flex flex-wrap gap-2",
                    Button {
                        submit: true,
                        size: ButtonSize::Small,
                        loading: busy(),
                        disabled: text.trim().is_empty(),
                        "Save"
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Small,
                        disabled: busy(),
                        onclick: move |_| {
                            draft.set(None);
                            error.set(None);
                        },
                        "Cancel"
                    }
                }
                if let Some(e) = error() {
                    Alert { title: "Could not rename it", "{e}" }
                }
            }
        } else {
            div {
                class: "flex items-start justify-between gap-3",
                h1 {
                    class: "min-w-0 text-[1.75rem] leading-9 font-semibold tracking-[-0.035em] text-balance break-words",
                    "{asset.name}"
                }
                if can_change {
                    div {
                        class: "-mr-3",
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Small,
                            onclick: move |_| draft.set(Some(asset.name.clone())),
                            "Rename"
                        }
                    }
                }
            }
        }
    }
}
