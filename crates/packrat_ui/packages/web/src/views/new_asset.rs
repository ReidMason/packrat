use dioxus::prelude::*;
use ui::{
    button_class, Alert, Button, ButtonSize, ButtonVariant, Card, EmptyState, Field, Page,
    PageHeader, PageWidth, SegmentedControl, Shape, Tone, CONTROL,
};

use super::add_photos::AddPhotos;
use super::asset_detail::LINK;
use super::location_picker::{LocationChoice, LocationPicker};
use super::photo_picker::{PhotoPicker, PickedPhoto};
use super::recent_store::{remember_recent, RecentBrief};
use super::suggest_details::{stop_suggesting, Edited, SuggestDetails};
use super::tag_picker::{unfinished_tag, TagPicker};
use crate::api_client::{self, AssetDto, CreateAssetRequest};
use crate::permissions::AssetEditingRefused;
use crate::photo::{shrink, Photo};
use crate::Route;

const PHOTOS: &str = "photos";
const BY_HAND: &str = "hand";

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
    let mut name_error = use_signal(|| Option::<String>::None);
    let mut error = use_signal(|| Option::<String>::None);
    let mut created = use_signal(|| Option::<AssetDto>::None);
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
        busy.set(false);
    };

    let create = move |_| {
        let wanted = name().trim().to_string();
        if wanted.is_empty() {
            name_error.set(Some("Give it a name.".into()));
            return;
        }
        if let Some(message) = unfinished_tag(&tag_text()) {
            error.set(Some(message));
            return;
        }
        let body = CreateAssetRequest {
            name: wanted,
            description: description(),
            parent_id: location().id(),
            is_container: is_container(),
            tags: tags(),
        };
        stop_suggesting(suggesting);
        busy.set(true);
        error.set(None);
        created.set(None);
        missed.set(None);
        spawn(async move {
            // Read first, so an unreadable file can be swapped before saving.
            let photo = match picked() {
                Some(picked) => match shrink(&picked.file).await {
                    Ok(photo) => Some(photo),
                    Err(e) => {
                        error.set(Some(e));
                        busy.set(false);
                        return;
                    }
                },
                None => None,
            };
            let token = auth_token();
            match api_client::create_asset(&api_base(), tenant_id, &body, token.as_deref()).await {
                Ok(asset) => {
                    remember_recent(recent, asset.tenant_id, asset.id, asset.name.clone());
                    if let Some(photo) = photo {
                        attach(asset.tenant_id, asset.id, photo).await;
                    }
                    picked.set(None);
                    created.set(Some(asset));
                    name.write().clear();
                    description.write().clear();
                    location.set(LocationChoice::default());
                    is_container.set(false);
                    tags.write().clear();
                    edited.set(Edited::default());
                    *list_gen.write() += 1;
                }
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };

    if refused() {
        return rsx! {
            Page {
                width: PageWidth::Narrow,
                PageHeader { title: "New asset" }
                EmptyState {
                    shape: Shape::Box,
                    title: "You can only view this workspace",
                    description: "Ask its owner if you need to add assets.",
                    action: rsx! {
                        Link {
                            class: button_class(ButtonVariant::Primary, ButtonSize::Medium),
                            to: Route::Home {},
                            "Go to dashboard"
                        }
                    },
                }
            }
        };
    }

    rsx! {
        Page {
            width: PageWidth::Narrow,
            PageHeader { title: "New asset" }
            SegmentedControl {
                name: "how",
                label: "How to add it",
                options: vec![(PHOTOS.into(), "From photos".into()), (BY_HAND.into(), "By hand".into())],
                value: if by_hand() { BY_HAND } else { PHOTOS },
                onchange: move |how| by_hand.set(how == BY_HAND),
            }
            // Hidden rather than removed, so switching keeps the selected photos and typed details.
            div {
                class: if by_hand() { "hidden" },
                Card { AddPhotos { tenant_id } }
            }
            div {
                class: if !by_hand() { "hidden" },
                Card {
                    Field {
                        label: "Name",
                        error: name_error(),
                        input {
                            class: CONTROL,
                            placeholder: "e.g. Canon R5",
                            aria_invalid: name_error.read().is_some(),
                            value: "{name}",
                            oninput: move |e| {
                                name.set(e.value());
                                name_error.set(None);
                                edited.write().name = true;
                            },
                        }
                    }
                    Field {
                        label: "Description (optional)",
                        error: None,
                        textarea {
                            class: CONTROL,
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
                        class: "grid gap-1.5",
                        span { class: "font-medium", "Photo (optional)" }
                        PhotoPicker { label: "Choose photo", picked, disabled: busy() }
                        if picked.read().is_some() {
                            div {
                                Button {
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Small,
                                    disabled: busy(),
                                    onclick: move |_| picked.set(None),
                                    "Remove photo"
                                }
                            }
                        }
                    }
                    div {
                        class: "grid gap-1.5",
                        span { class: "font-medium", "Tags (optional)" }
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
                        class: "flex min-h-10 items-center gap-3 font-medium",
                        input {
                            r#type: "checkbox",
                            class: "size-5 rounded-sm accent-primary focus-ring",
                            checked: is_container(),
                            onchange: move |e| {
                                is_container.set(e.checked());
                                edited.write().is_container = true;
                            },
                        }
                        "Can hold other assets"
                    }
                    if let Some(e) = error() {
                        Alert { title: "Not saved yet", "{e}" }
                    }
                    div {
                        Button { loading: busy(), onclick: create, "Create asset" }
                    }
                    if let Some(asset) = created() {
                        Alert {
                            tone: Tone::Success,
                            title: "Created “{asset.name}”",
                            Link {
                                class: "{LINK} justify-self-start",
                                to: Route::AssetDetail { tenant_id: asset.tenant_id, id: asset.id },
                                "Open asset"
                            }
                        }
                    }
                    if let Some(missed) = missed() {
                        Alert {
                            title: "Its photo was not added",
                            "{missed.message}"
                            div {
                                class: "pt-2",
                                Button {
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Small,
                                    loading: busy(),
                                    onclick: try_again,
                                    "Try the photo again"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
