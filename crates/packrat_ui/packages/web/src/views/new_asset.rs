use dioxus::prelude::*;

use super::add_photos::AddPhotos;
use super::choice::Choice;
use super::location_picker::{LocationChoice, LocationPicker};
use super::photo_picker::{PhotoPicker, PickedPhoto};
use super::recent_store::{remember_recent, RecentBrief};
use super::suggest_details::{stop_suggesting, Edited, SuggestDetails};
use super::tag_picker::{unfinished_tag, TagPicker};
use crate::api_client::{self, CreateAssetRequest};
use crate::permissions::AssetEditingRefused;
use crate::photo::{shrink, Photo};
use crate::Route;

/// A photo that did not upload, though its asset was created.
#[derive(Clone)]
struct MissedPhoto {
    tenant_id: i64,
    asset_id: i64,
    photo: Photo,
    message: String,
}

#[component]
pub fn NewAsset(tenant_id: i64) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let AssetEditingRefused(refused) = use_context();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();

    let mut by_hand = use_signal(|| false);
    let mut name = use_signal(String::new);
    let mut description = use_signal(String::new);
    let mut location = use_signal(LocationChoice::default);
    let mut is_container = use_signal(|| false);
    let mut tags = use_signal(Vec::<String>::new);
    let tag_text = use_signal(String::new);
    let mut picked = use_signal(|| Option::<PickedPhoto>::None);
    let mut missed = use_signal(|| Option::<MissedPhoto>::None);
    let mut edited = use_signal(Edited::default);
    let suggesting = use_signal(|| None);
    let mut flash = use_signal(|| Option::<String>::None);
    let mut last_created = use_signal(|| Option::<(i64, i64)>::None);
    let mut busy = use_signal(|| false);
    let mut list_gen = use_signal(|| 0u32);

    let attach = move |tenant_id: i64, asset_id: i64, photo: Photo| async move {
        let result = api_client::set_asset_photo(
            &api_base(),
            tenant_id,
            asset_id,
            photo.clone(),
            auth_token().as_deref(),
        )
        .await;
        missed.set(result.err().map(|message| MissedPhoto {
            tenant_id,
            asset_id,
            photo,
            message,
        }));
    };
    let try_again = move |_| async move {
        let Some(photo) = missed() else { return };
        busy.set(true);
        attach(photo.tenant_id, photo.asset_id, photo.photo).await;
        if missed.peek().is_none() {
            flash.set(Some("Photo added.".into()));
        }
        busy.set(false);
    };

    if refused() {
        return rsx! {
            div {
                class: "max-w-lg mx-auto px-4 py-8 space-y-4",
                h1 { class: "text-2xl font-semibold text-ui-text tracking-tight", "New asset" }
                p { class: "text-sm text-ui-text-muted",
                    "You can view this workspace, but you don't have permission to add assets to it."
                }
                Link {
                    class: "inline-block text-sm font-medium text-ui-primary hover:underline",
                    to: Route::Home {},
                    "Back to dashboard"
                }
            }
        };
    }

    rsx! {
        div {
            class: "max-w-lg mx-auto px-4 py-8 space-y-8",

            div {
                class: "space-y-1",
                h1 { class: "text-2xl font-semibold text-ui-text tracking-tight", "New asset" }
            }

            fieldset {
                legend { class: "mb-2 text-sm text-ui-text-muted", "How do you want to add it?" }
                div {
                    class: "grid gap-3 sm:grid-cols-2",
                    Choice {
                        group: "how",
                        label: "From photos",
                        hint: "Review them in the inbox before they become assets.",
                        checked: !by_hand(),
                        on_pick: move |_| by_hand.set(false),
                    }
                    Choice {
                        group: "how",
                        label: "Enter by hand",
                        hint: "Type the details of one asset yourself.",
                        checked: by_hand(),
                        on_pick: move |_| by_hand.set(true),
                    }
                }
            }

            // Hidden rather than removed, so switching keeps the selected photos and typed details.
            div {
                class: if by_hand() { "hidden" } else { "rounded-xl border border-ui-bg-dim bg-ui-bg-accent p-6" },
                AddPhotos { tenant_id }
            }
            div {
                class: if by_hand() { "rounded-xl border border-ui-bg-dim bg-ui-bg-accent p-6 space-y-5" } else { "hidden" },

                p { class: "text-sm text-ui-text-muted",
                    "Only the name is required. Pick the container it is stored in, or leave it at the top level."
                }

                div {
                    class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                    span { "Photo (optional)" }
                    PhotoPicker { label: "Choose photo", picked, disabled: busy() }
                    if picked.read().is_some() {
                        button {
                            r#type: "button",
                            class: "self-start text-sm font-medium text-ui-text-muted hover:text-ui-error disabled:opacity-50",
                            disabled: busy(),
                            onclick: move |_| picked.set(None),
                            "Remove photo"
                        }
                    }
                }

                label {
                    class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                    span { "Name" }
                    input {
                        class: "bg-ui-bg-dim border border-ui-bg-dim rounded-lg px-3 py-2.5 text-ui-text placeholder:text-ui-text-dim focus:outline-none focus:ring-2 focus:ring-ui-secondary",
                        placeholder: "e.g. Canon R5",
                        value: "{name}",
                        oninput: move |e| {
                            name.set(e.value());
                            edited.write().name = true;
                        },
                    }
                }

                label {
                    class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                    span { "Description (optional)" }
                    textarea {
                        class: "bg-ui-bg-dim border border-ui-bg-dim rounded-lg px-3 py-2.5 text-ui-text placeholder:text-ui-text-dim focus:outline-none focus:ring-2 focus:ring-ui-secondary",
                        rows: 3,
                        placeholder: "e.g. Bought second-hand, spare battery in the case",
                        value: "{description}",
                        oninput: move |e| {
                            description.set(e.value());
                            edited.write().description = true;
                        },
                    }
                }

                SuggestDetails {
                    tenant_id,
                    edited,
                    name,
                    description,
                    tags,
                    tag_text,
                    is_container,
                    task: suggesting,
                    disabled: busy(),
                }

                div {
                    class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                    span { "Tags (optional)" }
                    TagPicker {
                        tenant_id,
                        tags: tags(),
                        text: tag_text,
                        on_change: move |changed| {
                            tags.set(changed);
                            edited.write().tags = true;
                        },
                        disabled: busy(),
                    }
                }

                LocationPicker {
                    tenant_id,
                    name,
                    description,
                    tags,
                    choice: location,
                    on_change: move |choice| location.set(choice),
                    refresh: list_gen,
                    disabled: busy,
                }

                label {
                    class: "flex items-start gap-3 text-sm text-ui-text",
                    input {
                        r#type: "checkbox",
                        class: "mt-1 accent-ui-primary",
                        checked: is_container(),
                        onchange: move |e| {
                            is_container.set(e.checked());
                            edited.write().is_container = true;
                        },
                    }
                    span {
                        class: "flex flex-col",
                        "This is a container"
                        span { class: "text-xs text-ui-text-muted", "Other assets can be stored in it." }
                    }
                }

                div {
                    class: "flex flex-wrap gap-3",
                    button {
                        class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2.5 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                        disabled: busy(),
                        onclick: move |_| {
                            let base = api_base();
                            let n = name().trim().to_string();
                            if n.is_empty() {
                                flash.set(Some("Name is required.".into()));
                                return;
                            }
                            if let Some(message) = unfinished_tag(&tag_text()) {
                                flash.set(Some(message));
                                return;
                            }
                            let body = CreateAssetRequest {
                                name: n,
                                description: description(),
                                parent_id: location().id(),
                                is_container: is_container(),
                                tags: tags(),
                            };
                            let recent_sig = recent;
                            let token = auth_token();
                            let tid = tenant_id;
                            stop_suggesting(suggesting);
                            busy.set(true);
                            flash.set(None);
                            last_created.set(None);
                            missed.set(None);
                            spawn(async move {
                                // Read first, so an unreadable file can be swapped before saving.
                                let photo = match picked() {
                                    Some(picked) => match shrink(&picked.file).await {
                                        Ok(photo) => Some(photo),
                                        Err(err) => {
                                            flash.set(Some(format!("Error: {err}")));
                                            busy.set(false);
                                            return;
                                        }
                                    },
                                    None => None,
                                };
                                match api_client::create_asset(
                                        &base,
                                        tid,
                                        &body,
                                        token.as_deref(),
                                    )
                                    .await
                                {
                                    Ok(asset) => {
                                        remember_recent(
                                            recent_sig,
                                            asset.tenant_id,
                                            asset.id,
                                            asset.name.clone(),
                                        );
                                        if let Some(photo) = photo {
                                            attach(asset.tenant_id, asset.id, photo).await;
                                        }
                                        picked.set(None);
                                        last_created.set(Some((asset.tenant_id, asset.id)));
                                        flash.set(Some(format!("Created “{}”.", asset.name)));
                                        name.write().clear();
                                        description.write().clear();
                                        location.set(LocationChoice::default());
                                        is_container.set(false);
                                        tags.write().clear();
                                        edited.set(Edited::default());
                                        *list_gen.write() += 1;
                                    }
                                    Err(err) => flash.set(Some(format!("Error: {err}"))),
                                }
                                busy.set(false);
                            });
                        },
                        if busy() { "Saving…" } else { "Create asset" }
                    }
                    Link {
                        class: "rounded-lg border border-ui-bg-dim px-4 py-2.5 text-sm font-medium text-ui-text hover:bg-ui-bg-dim",
                        to: Route::Home {},
                        "Back to dashboard"
                    }
                }

                if let Some(msg) = flash() {
                    p { class: "text-sm text-ui-info", "{msg}" }
                }
                if let Some(missed) = missed() {
                    div {
                        role: "alert",
                        class: "space-y-2 text-sm",
                        p { class: "text-ui-error", "Its photo was not added. {missed.message}" }
                        button {
                            r#type: "button",
                            class: "font-medium text-ui-primary hover:underline disabled:opacity-50",
                            disabled: busy(),
                            onclick: try_again,
                            "Try the photo again"
                        }
                    }
                }
                if let Some((ltid, lid)) = last_created() {
                    p { class: "pt-2",
                        Link {
                            class: "text-sm font-medium text-ui-primary hover:underline",
                            to: Route::AssetDetail { tenant_id: ltid, id: lid },
                            "Open asset →"
                        }
                    }
                }
            }
        }
    }
}
