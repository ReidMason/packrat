use dioxus::prelude::*;

use crate::uploads::{ChosenPhoto, NewLocation, Uploads};
use crate::{api_client, Route};

const BUTTON: &str = "items-center rounded-lg px-4 py-2.5 text-sm font-medium cursor-pointer focus-within:ring-2 focus-within:ring-ui-secondary has-disabled:opacity-50 has-disabled:cursor-default";

const NO_LOCATION: &str = "none";

/// Turns each chosen photo into a draft, or into a group photo if it shows several things. A photo
/// chosen by itself opens its draft.
#[component]
pub fn AddPhotos(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut uploads = use_context::<Uploads>();
    let navigator = use_navigator();

    let mut location_sel = use_signal(String::new);
    // The value is blank to keep each photo's own location.
    let mut retry_sel = use_signal(String::new);
    let containers = use_resource(move || async move {
        // A photo may have failed because its container is gone.
        let _ = (uploads.batches_ended)();
        let assets =
            api_client::list_assets(&api_base(), tenant_id(), auth_token().as_deref()).await;
        assets.map(|mut assets| {
            assets.retain(|asset| asset.is_container);
            assets
        })
    });

    let mut several = use_signal(|| false);
    let can_split = use_resource(move || async move {
        api_client::fetch_features(&api_base(), auth_token().as_deref())
            .await
            .is_ok_and(|features| features.suggest_details)
    });
    let can_split = move || can_split() == Some(true);

    // A draft added while nobody was looking at the inbox should not open later.
    use_hook(move || uploads.to_open.set(None));
    use_effect(move || {
        let draft = (uploads.to_open)();
        if let Some(draft) = draft {
            uploads.to_open.set(None);
            navigator.push(Route::DraftDetail {
                tenant_id: draft.tenant_id,
                id: draft.id,
            });
        }
    });

    let on_choose = move |evt: FormEvent| {
        let files = evt.files();
        let alone = files.len() == 1;
        let location_id = containers
            .read()
            .as_ref()
            .and_then(|loaded| loaded.as_ref().ok())
            .and_then(|list| list.iter().find(|c| c.id.to_string() == location_sel()))
            .map(|container| container.id);
        let several_things = can_split() && several();
        let photos = files
            .into_iter()
            .map(|file| ChosenPhoto {
                file,
                tenant_id: tenant_id(),
                location_id,
                several_things,
                alone,
            })
            .collect();
        uploads.start(photos, api_base, auth_token);
    };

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
    let added = (uploads.added)();
    let failed = (uploads.failed)();

    rsx! {
        div {
            class: "space-y-4",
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
            if can_split() {
                div {
                    class: "space-y-1 text-sm",
                    label {
                        class: "flex items-center gap-3 text-ui-text",
                        input {
                            r#type: "checkbox",
                            class: "accent-ui-primary",
                            aria_describedby: "several-things-tip",
                            checked: several(),
                            disabled: busy,
                            onchange: move |e| several.set(e.checked()),
                        }
                        "Several things in each photo"
                    }
                    p {
                        id: "several-things-tip",
                        role: "status",
                        class: "text-ui-text-muted",
                        if several() { "Lay things out with a gap between them" }
                    }
                }
            }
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
                        disabled: busy,
                        onchange: on_choose,
                    }
                }
                label {
                    class: "inline-flex border border-ui-primary text-ui-primary hover:bg-ui-primary/10 {BUTTON}",
                    "Choose photos"
                    input {
                        class: "sr-only",
                        r#type: "file",
                        accept: "image/*",
                        multiple: true,
                        disabled: busy,
                        onchange: on_choose,
                    }
                }
            }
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
            div {
                role: "status",
                if !busy && added > 0 {
                    p { class: "text-sm text-ui-text-muted",
                        if added == 1 { "1 photo added to the inbox." } else { "{added} photos added to the inbox." }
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
