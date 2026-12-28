use std::rc::Rc;

use dioxus::html::FileData;
use dioxus::prelude::*;

use super::choice::Choice;
use crate::api_client::AssetDto;
use crate::features::use_has_model;
use crate::photo::{empty_file_input, ObjectUrl};
use crate::uploads::{ChosenPhoto, NewLocation, Uploads};
use crate::{api_client, Route};

const BUTTON: &str = "items-center rounded-lg px-4 py-2.5 text-sm font-medium cursor-pointer focus-within:ring-2 focus-within:ring-ui-secondary has-disabled:opacity-50 has-disabled:cursor-default";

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
    file: FileData,
    preview: Option<Rc<ObjectUrl>>,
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
    let on_choose = move |evt: FormEvent| {
        for file in evt.files() {
            let preview = ObjectUrl::of_file(&file).map(Rc::new);
            let id = next_id();
            selected.write().push(Selected { id, file, preview });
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
            .map(|photo| ChosenPhoto {
                file: photo.file,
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
            class: "space-y-5",
            if can_split() {
                fieldset {
                    class: "space-y-2",
                    disabled: busy,
                    legend { class: "mb-2 text-sm text-ui-text-muted", "What's in each photo?" }
                    div {
                        class: "grid gap-3 sm:grid-cols-2",
                        Choice {
                            group: "things",
                            label: "One thing",
                            hint: "Each photo becomes one draft.",
                            checked: !several(),
                            on_pick: move |_| several.set(false),
                        }
                        Choice {
                            group: "things",
                            label: "Several things",
                            hint: "Each thing gets its own draft.",
                            checked: several(),
                            on_pick: move |_| several.set(true),
                        }
                    }
                    p {
                        role: "status",
                        class: "text-sm text-ui-text-muted",
                        if several() { "Lay things out the right way up, with a gap between them" }
                    }
                }
            }
            match containers() {
                Some(Ok(list)) if !list.is_empty() => rsx! {
                    label {
                        class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                        span { "These are all in… (optional)" }
                        select {
                            class: "bg-ui-bg-dim border border-ui-bg-dim rounded-lg px-3 py-2.5 text-ui-text focus:outline-none focus:ring-2 focus:ring-ui-secondary disabled:opacity-50",
                            value: "{location_sel}",
                            disabled: busy,
                            onchange: move |e| location_sel.set(e.value()),
                            option { value: "", "— Not chosen —" }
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
                    p { class: "text-sm text-ui-error", "Could not load containers. {e}" }
                },
                _ => rsx! {},
            }
            div {
                class: "flex flex-wrap gap-3",
                label {
                    class: "hidden pointer-coarse:inline-flex border border-ui-primary text-ui-primary hover:bg-ui-primary/10 {BUTTON}",
                    "Take photo"
                    input {
                        class: "sr-only",
                        r#type: "file",
                        accept: "image/*",
                        capture: "environment",
                        disabled: busy,
                        onclick: empty_file_input,
                        onchange: on_choose,
                    }
                }
                label {
                    class: "inline-flex border border-ui-primary text-ui-primary hover:bg-ui-primary/10 {BUTTON}",
                    if count == 0 { "Choose photos" } else { "Add more photos" }
                    input {
                        class: "sr-only",
                        r#type: "file",
                        accept: "image/*",
                        multiple: true,
                        disabled: busy,
                        onclick: empty_file_input,
                        onchange: on_choose,
                    }
                }
            }
            p {
                role: "status",
                class: "text-sm text-ui-text",
                if count > 0 { "{count_photos(count)} selected" }
            }
            if count > 0 {
                ul {
                    class: "grid grid-cols-3 gap-3 sm:grid-cols-4",
                    for photo in selected() {
                        li {
                            key: "{photo.id}",
                            class: "min-w-0 space-y-1 text-xs",
                            if let Some(preview) = &photo.preview {
                                img {
                                    class: "aspect-square w-full rounded-lg bg-ui-bg-dim object-cover",
                                    src: preview.as_str(),
                                    alt: photo.file.name(),
                                }
                            }
                            button {
                                r#type: "button",
                                class: "w-full rounded-lg py-1.5 font-medium text-ui-text-muted hover:text-ui-error",
                                aria_label: "Remove {photo.file.name()}",
                                onclick: move |_| selected.write().retain(|other| other.id != photo.id),
                                "Remove"
                            }
                        }
                    }
                }
                button {
                    r#type: "button",
                    class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2.5 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                    disabled: busy,
                    onclick: upload,
                    "Upload {count_photos(count)}"
                }
            }
            UploadStatus { tenant_id }
            div {
                role: "status",
                if !busy && count == 0 && added > 0 {
                    p { class: "text-sm text-ui-text-muted",
                        "{count_photos(added)} added to the inbox. "
                        Link {
                            class: "font-medium text-ui-primary hover:underline",
                            to: Route::Inbox { tenant_id: tenant_id() },
                            "Go to inbox"
                        }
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
            class: "space-y-4",
            if let Some(progress) = progress {
                label {
                    class: "flex flex-col gap-2 text-sm text-ui-text-muted",
                    if progress.total == 1 {
                        span { "Uploading photo…" }
                    } else {
                        span { "Uploaded {progress.done} of {progress.total} photos. Keep this tab open until they finish." }
                        progress {
                            class: "h-2 w-full appearance-none overflow-hidden rounded-full bg-ui-bg-dim [&::-webkit-progress-bar]:bg-ui-bg-dim [&::-webkit-progress-value]:bg-ui-primary [&::-moz-progress-bar]:bg-ui-primary",
                            max: "{progress.total}",
                            value: "{progress.done}",
                        }
                    }
                }
            }
            if !failed.is_empty() {
                div {
                    role: "alert",
                    class: "space-y-2 text-sm",
                    p { class: "text-ui-error",
                        if failed.len() == 1 { "1 photo was not uploaded." } else { "{failed.len()} photos were not uploaded." }
                    }
                    ul {
                        class: "space-y-1 text-ui-text-muted",
                        for (index, failed) in failed.iter().enumerate() {
                            li { key: "{index}", class: "break-words", "{failed.photo.file.name()}: {failed.message}" }
                        }
                    }
                    if failed.iter().any(|failed| failed.photo.tenant_id == tenant_id()) {
                        label {
                            class: "flex flex-col gap-2 text-ui-text-muted",
                            span { "Location when trying again" }
                            select {
                                class: "bg-ui-bg-dim border border-ui-bg-dim rounded-lg px-3 py-2.5 text-ui-text focus:outline-none focus:ring-2 focus:ring-ui-secondary disabled:opacity-50",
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
                    div {
                        class: "flex gap-4",
                        button {
                            r#type: "button",
                            class: "font-medium text-ui-primary hover:underline disabled:opacity-50",
                            disabled: busy,
                            onclick: retry,
                            "Try again"
                        }
                        button {
                            r#type: "button",
                            class: "font-medium text-ui-text-muted hover:underline disabled:opacity-50",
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
