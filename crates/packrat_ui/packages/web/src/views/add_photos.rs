use dioxus::html::FileData;
use dioxus::prelude::*;
use ui::{
    Alert, Button, ButtonSize, ButtonVariant, Field, Icon, Reveal, Shape, Spinner, Tone, CONTROL,
};

use super::asset_detail::LINK;
use super::choice::Choice;
use super::photo_picker::{PhotoButtons, PickedPhoto};
use crate::api_client::AssetDto;
use crate::features::use_has_model;
use crate::uploads::{ChosenPhoto, NewLocation, Uploads};
use crate::{api_client, Route};

const NO_LOCATION: &str = "none";

fn use_containers(tenant_id: ReadSignal<i64>) -> Resource<Result<Vec<AssetDto>, String>> {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let uploads = use_context::<Uploads>();
    use_resource(move || async move {
        // A photo may have failed because its container is gone.
        let _ = (uploads.batches_ended)();
        let assets =
            api_client::list_assets(&api_base(), tenant_id(), auth_token().as_deref()).await;
        assets.map(|mut assets| {
            assets.retain(|asset| asset.is_container);
            assets
        })
    })
}

fn count_photos(count: usize) -> String {
    match count {
        1 => "1 photo".into(),
        _ => format!("{count} photos"),
    }
}

#[derive(Clone)]
struct Selected {
    id: usize,
    photo: PickedPhoto,
}

/// Turns each selected photo into a draft, or into a group photo if it shows several things.
/// Nothing is uploaded until the person confirms.
#[component]
pub fn AddPhotos(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut uploads = use_context::<Uploads>();

    let mut location_sel = use_signal(String::new);
    let containers = use_containers(tenant_id);

    let mut several = use_signal(|| false);
    let has_model = use_has_model();
    let can_split = move || has_model() == Some(true);

    use_hook(move || {
        if uploads.progress.peek().is_none() {
            uploads.added.set(0);
        }
    });

    let mut selected = use_signal(Vec::<Selected>::new);
    let mut next_id = use_signal(|| 0);
    let on_choose = move |files: Vec<FileData>| {
        for file in files {
            let id = next_id();
            let photo = PickedPhoto::from(file);
            selected.write().push(Selected { id, photo });
            next_id += 1;
        }
    };

    let upload = move |_| {
        let location_id = containers
            .read()
            .as_ref()
            .and_then(|loaded| loaded.as_ref().ok())
            .and_then(|list| list.iter().find(|c| c.id.to_string() == location_sel()))
            .map(|container| container.id);
        let several_things = can_split() && several();
        let photos = selected
            .take()
            .into_iter()
            .map(|selected| ChosenPhoto {
                file: selected.photo.file,
                tenant_id: tenant_id(),
                location_id,
                several_things,
            })
            .collect();
        uploads.start(photos, api_base, auth_token);
    };

    let busy = (uploads.progress)().is_some();
    let added = (uploads.added)();
    let count = selected.read().len();

    rsx! {
        div {
            class: "grid gap-5",
            if can_split() {
                fieldset {
                    disabled: busy,
                    legend { class: "mb-1.5 font-medium", "What's in each photo?" }
                    div {
                        class: "grid gap-3 sm:grid-cols-2",
                        Choice {
                            group: "things",
                            label: "One thing",
                            hint: "Each photo becomes one draft",
                            checked: !several(),
                            on_pick: move |_| several.set(false),
                        }
                        Choice {
                            group: "things",
                            label: "Several things",
                            hint: "Each thing gets its own draft",
                            checked: several(),
                            on_pick: move |_| several.set(true),
                        }
                    }
                    div {
                        role: "status",
                        Reveal {
                            show: several(),
                            p { class: "pt-1.5 text-muted-foreground",
                                "Lay things out the right way up, with a gap between them"
                            }
                        }
                    }
                }
            }
            match containers() {
                Some(Ok(list)) if !list.is_empty() => rsx! {
                    Field {
                        label: "Where they are (optional)",
                        error: None,
                        select {
                            class: CONTROL,
                            value: "{location_sel}",
                            disabled: busy,
                            onchange: move |e| location_sel.set(e.value()),
                            option { value: "", "Not chosen" }
                            for container in list {
                                option {
                                    key: "{container.id}",
                                    value: "{container.id}",
                                    "{container.name}"
                                }
                            }
                        }
                    }
                },
                Some(Err(e)) => rsx! {
                    Alert { title: "Could not load containers", "{e}" }
                },
                _ => rsx! {},
            }
            div {
                class: "grid justify-items-center gap-4 rounded-well bg-well p-4",
                if count == 0 {
                    p { class: "pt-4 text-center text-muted-foreground", "Drafts wait in the inbox until someone approves them" }
                } else {
                    ul {
                        class: "grid w-full grid-cols-3 gap-3 sm:grid-cols-4",
                        for Selected { id, photo } in selected() {
                            li {
                                key: "{id}",
                                class: "relative flex aspect-square items-center justify-center overflow-hidden rounded-control bg-tint text-tint-foreground",
                                if let Some(preview) = &photo.preview {
                                    img {
                                        class: "size-full object-cover",
                                        src: preview.as_str(),
                                        alt: photo.file.name(),
                                    }
                                } else {
                                    Icon { shape: Shape::Box }
                                }
                                button {
                                    r#type: "button",
                                    class: "absolute top-1 right-1 flex size-8 items-center justify-center rounded-full bg-popover text-foreground shadow-lift focus-ring hover:bg-well motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow",
                                    aria_label: "Remove {photo.file.name()}",
                                    onclick: move |_| selected.write().retain(|other| other.id != id),
                                    Icon { shape: Shape::Close, class: "size-4" }
                                }
                            }
                        }
                    }
                }
                div {
                    class: if count == 0 { "pb-4" },
                    PhotoButtons {
                        label: if count == 0 { "Choose photos" } else { "Add more photos" },
                        multiple: true,
                        disabled: busy,
                        on_pick: on_choose,
                    }
                }
            }
            p {
                role: "status",
                class: "sr-only",
                if count > 0 { "{count_photos(count)} selected" }
            }
            if count > 0 {
                div {
                    Button { disabled: busy, onclick: upload, "Upload {count_photos(count)}" }
                }
            }
            UploadStatus { tenant_id }
            div {
                role: "status",
                class: "empty:hidden",
                if !busy && count == 0 && added > 0 {
                    Alert {
                        tone: Tone::Success,
                        title: "{count_photos(added)} added to the inbox",
                        Link { class: "{LINK} justify-self-start", to: Route::Inbox { tenant_id: tenant_id() }, "Go to inbox" }
                    }
                }
            }
        }
    }
}

/// How the current upload is going, and what to do about photos that failed.
#[component]
pub fn UploadStatus(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut uploads = use_context::<Uploads>();
    let containers = use_containers(tenant_id);
    // The value is blank to keep each photo's own location.
    let mut retry_sel = use_signal(String::new);

    let retry = move |_| {
        let location = match retry_sel.take().as_str() {
            "" => None,
            picked => Some(NewLocation {
                tenant_id: tenant_id(),
                location_id: picked.parse().ok(),
            }),
        };
        uploads.retry_failed(location, api_base, auth_token);
    };

    let progress = (uploads.progress)();
    let busy = progress.is_some();
    let failed = (uploads.failed)();
    if !busy && failed.is_empty() {
        return rsx! {};
    }

    rsx! {
        div {
            class: "grid gap-4 text-sm",
            if let Some(progress) = progress {
                label {
                    class: "grid gap-2 rounded-well bg-well p-4 font-medium",
                    if progress.total == 1 {
                        span {
                            class: "flex items-center gap-3",
                            Spinner {}
                            "Uploading photo"
                        }
                    } else {
                        span { "Uploaded {progress.done} of {progress.total} photos" }
                        progress {
                            class: "h-2 w-full appearance-none overflow-hidden rounded-full bg-input/40 [&::-webkit-progress-bar]:bg-transparent [&::-webkit-progress-value]:rounded-full [&::-webkit-progress-value]:bg-primary [&::-moz-progress-bar]:rounded-full [&::-moz-progress-bar]:bg-primary",
                            max: "{progress.total}",
                            value: "{progress.done}",
                        }
                        span { class: "font-normal text-muted-foreground", "Keep this tab open until they finish" }
                    }
                }
            }
            if !failed.is_empty() {
                Alert {
                    title: if failed.len() == 1 { "1 photo was not uploaded".to_string() } else { format!("{} photos were not uploaded", failed.len()) },
                    ul {
                        class: "grid gap-1",
                        for (index, failed) in failed.iter().enumerate() {
                            li { key: "{index}", class: "break-words", "{failed.photo.file.name()}: {failed.message}" }
                        }
                    }
                    if failed.iter().any(|failed| failed.photo.tenant_id == tenant_id()) {
                        div {
                            class: "pt-2",
                            Field {
                                label: "Location when trying again",
                                error: None,
                                select {
                                    class: CONTROL,
                                    disabled: busy,
                                    onchange: move |e| retry_sel.set(e.value()),
                                    option { value: "", selected: retry_sel().is_empty(), "As chosen before" }
                                    option { value: NO_LOCATION, selected: retry_sel() == NO_LOCATION, "No location" }
                                    if let Some(Ok(list)) = &*containers.read() {
                                        for container in list {
                                            option {
                                                key: "{container.id}",
                                                value: "{container.id}",
                                                selected: retry_sel() == container.id.to_string(),
                                                "{container.name}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div {
                        class: "flex flex-wrap gap-2 pt-2",
                        Button {
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Small,
                            disabled: busy,
                            onclick: retry,
                            "Try again"
                        }
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Small,
                            disabled: busy,
                            onclick: move |_| uploads.failed.set(vec![]),
                            "Dismiss"
                        }
                    }
                }
            }
        }
    }
}
