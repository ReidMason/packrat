use dioxus::prelude::*;
use ui::{Alert, Button, ButtonSize, ButtonVariant, Dialog, Icon, Lightbox, Shape};

use super::photo_image::PhotoImage;
use super::photo_picker::{PhotoButtons, PickedPhoto};
use crate::permissions::CanEditAssets;
use crate::{api_client, photo};

// Its own shape up to a height, then cropped, so a photo always fills its frame.
const FRAME: &str =
    "block aspect-[auto_4/3] max-h-[32rem] min-h-48 w-full rounded-panel object-cover";
const WHOLE: &str = "block max-h-[calc(100dvh-3rem)] max-w-[calc(100vw-2rem)] object-contain";
const TOOLBAR: &str = "absolute right-3 bottom-3 flex max-w-[calc(100%-1.5rem)] flex-wrap items-center justify-end gap-1 rounded-card bg-popover p-1 text-sm shadow-overlay";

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
    let mut viewing = use_signal(|| false);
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
    let choose = move |label: &str, ghost: bool| {
        rsx! {
            PhotoButtons {
                label,
                ghost,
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
            class: "grid content-start gap-3",
            if picked.read().is_some() {
                div {
                    class: "relative",
                    if let Some(preview) = preview {
                        img { class: FRAME, src: preview.as_str(), alt: "Chosen photo" }
                    } else {
                        div { class: "{FRAME} bg-well" }
                    }
                    div {
                        class: TOOLBAR,
                        {choose("Choose another", true)}
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Small,
                            disabled: busy(),
                            onclick: move |_| {
                                picked.set(None);
                                error.set(None);
                            },
                            "Cancel"
                        }
                        Button { size: ButtonSize::Small, loading: busy(), onclick: save, "Save photo" }
                    }
                }
            } else if has_photo {
                div {
                    class: "relative",
                    button {
                        r#type: "button",
                        aria_label: "View the whole photo",
                        class: "block w-full cursor-zoom-in rounded-panel focus-ring",
                        onclick: move |_| viewing.set(true),
                        PhotoImage {
                            url: api_client::asset_photo_url(&api_base(), tenant_id, asset_id),
                            alt: "Photo of {name}",
                            class: FRAME,
                            version,
                        }
                    }
                    if can_change {
                        div {
                            class: TOOLBAR,
                            {choose("Replace", true)}
                            Button {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Small,
                                onclick: move |_| removing.set(true),
                                "Remove"
                                span { class: "sr-only", "photo" }
                            }
                        }
                    }
                }
                Lightbox {
                    open: viewing,
                    on_close: move |()| viewing.set(false),
                    label: "Photo of {name}",
                    if viewing() {
                        PhotoImage {
                            url: api_client::asset_photo_url(&api_base(), tenant_id, asset_id),
                            alt: "Photo of {name}",
                            class: WHOLE,
                            version,
                        }
                    }
                }
            } else {
                div {
                    class: "flex min-h-64 flex-col items-center justify-center gap-5 rounded-panel bg-well p-6 lg:min-h-96",
                    span {
                        class: "flex size-20 items-center justify-center rounded-card bg-tint text-tint-foreground",
                        Icon { shape: Shape::Box, class: "size-8" }
                    }
                    {choose("Add photo", false)}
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
