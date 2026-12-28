use dioxus::prelude::*;
use ui::{Alert, Button, ButtonVariant, Dialog, EmptyState, Shape};

use super::photo_image::PhotoImage;
use super::photo_picker::{PhotoButtons, PickedPhoto};
use crate::permissions::CanEditAssets;
use crate::{api_client, photo};

const FRAME: &str = "w-full min-h-48 max-h-[60vh] rounded-card bg-card object-contain shadow-lift";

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

    let mut picked = use_signal(|| Option::<PickedPhoto>::None);
    let mut removing = use_signal(|| false);
    let mut version = use_signal(|| 0u32);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let mut finish = move |result: Result<(), String>| {
        busy.set(false);
        removing.set(false);
        match result {
            Ok(()) => {
                picked.set(None);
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

    let can_change = can_edit() && !deleted;
    let preview = picked().and_then(|photo| photo.preview);
    let choose = move |label: &str| {
        rsx! {
            PhotoButtons {
                label,
                disabled: busy(),
                on_pick: move |files: Vec<_>| {
                    error.set(None);
                    picked.set(files.into_iter().next().map(PickedPhoto::from));
                },
            }
        }
    };

    if picked.read().is_none() && !has_photo && !can_change {
        return rsx! {};
    }

    rsx! {
        div {
            class: "grid gap-3",
            if picked.read().is_some() {
                if let Some(preview) = preview {
                    img { class: FRAME, src: preview.as_str(), alt: "Chosen photo" }
                }
                div {
                    class: "flex flex-wrap gap-2",
                    Button { loading: busy(), onclick: save, "Save photo" }
                    {choose("Choose another")}
                    Button {
                        variant: ButtonVariant::Ghost,
                        disabled: busy(),
                        onclick: move |_| {
                            picked.set(None);
                            error.set(None);
                        },
                        "Cancel"
                    }
                }
            } else if has_photo {
                PhotoImage {
                    url: api_client::asset_photo_url(&api_base(), tenant_id, asset_id),
                    alt: "Photo of {name}",
                    class: FRAME,
                    version,
                }
                if can_change {
                    div {
                        class: "flex flex-wrap gap-2",
                        {choose("Replace photo")}
                        Button {
                            variant: ButtonVariant::Ghost,
                            onclick: move |_| removing.set(true),
                            "Remove photo"
                        }
                    }
                }
            } else {
                EmptyState {
                    shape: Shape::Box,
                    title: "No photo yet",
                    action: choose("Add photo"),
                }
            }
            if let Some(e) = error() {
                Alert { title: "Could not change the photo", "{e}" }
            }
        }
        Dialog {
            open: removing,
            on_close: move |()| removing.set(false),
            title: "Remove this photo?",
            actions: rsx! {
                Button {
                    variant: ButtonVariant::Outline,
                    disabled: busy(),
                    onclick: move |_| removing.set(false),
                    "Cancel"
                }
                Button {
                    variant: ButtonVariant::Destructive,
                    loading: busy(),
                    onclick: remove,
                    "Remove photo"
                }
            },
            "This can't be undone."
        }
    }
}
