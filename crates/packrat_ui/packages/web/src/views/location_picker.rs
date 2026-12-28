use dioxus::prelude::*;

use crate::api_client::{self, SuggestLocationsRequest};

#[cfg(target_arch = "wasm32")]
const TYPING_PAUSE_MS: u32 = 250;

/// Picks a location, offering the best matches for the details so far above the full list of
/// containers. Saves nothing and never picks by itself: `on_change` gets what the person chose.
/// Give `asset_id` for an existing asset, and change `refresh` when the workspace's assets change.
#[component]
pub fn LocationPicker(
    tenant_id: ReadSignal<i64>,
    #[props(default)] asset_id: ReadSignal<Option<i64>>,
    name: ReadSignal<String>,
    description: ReadSignal<String>,
    tags: ReadSignal<Vec<String>>,
    selected: Option<i64>,
    on_change: EventHandler<Option<i64>>,
    #[props(default)] refresh: ReadSignal<u32>,
    #[props(default)] disabled: bool,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let containers = use_resource(move || async move {
        refresh();
        let own_id = asset_id();
        let mut assets =
            api_client::list_assets(&api_base(), tenant_id(), auth_token().as_deref()).await?;
        assets.retain(|asset| asset.is_container && Some(asset.id) != own_id);
        Ok::<_, String>(assets)
    });

    let details = use_memo(move || SuggestLocationsRequest {
        asset_id: asset_id(),
        name: name().trim().to_string(),
        description: description().trim().to_string(),
        tags: tags(),
    });
    let suggestions = use_resource(move || async move {
        refresh();
        let details = details();
        let base = api_base();
        let token = auth_token();
        let tenant_id = tenant_id();
        if details.is_blank() {
            return Ok(None);
        }
        pause().await;
        api_client::suggest_locations(&base, tenant_id, &details, token.as_deref())
            .await
            .map(Some)
    });

    let has_containers = matches!(containers(), Some(Ok(list)) if !list.is_empty());

    rsx! {
        div {
            class: "flex flex-col gap-2 text-sm text-ui-text-muted",
            span { "Location" }

            if has_containers {
                div {
                    class: "flex flex-col gap-2",
                    aria_live: "polite",
                    match suggestions() {
                        Some(Ok(Some(list))) if list.is_empty() => rsx! {
                            p { class: "text-xs", "No good match. Choose a container, or leave it blank." }
                        },
                        Some(Ok(Some(list))) => rsx! {
                            p { class: "text-xs", "Suggested" }
                            ul {
                                class: "flex flex-col gap-2",
                                for suggestion in list {
                                    li {
                                        key: "{suggestion.id}",
                                        button {
                                            r#type: "button",
                                            class: "w-full rounded-lg border border-ui-bg-dim bg-ui-bg-dim/50 px-3 py-2 text-left hover:border-ui-secondary focus:outline-none focus-visible:ring-2 focus-visible:ring-ui-secondary aria-pressed:border-ui-primary disabled:opacity-50",
                                            aria_pressed: selected == Some(suggestion.id),
                                            disabled,
                                            onclick: move |_| on_change.call(Some(suggestion.id)),
                                            span { class: "block break-words font-medium text-ui-text", "{suggestion.name}" }
                                            span { class: "block break-words text-xs", {suggestion.reasons.join(" · ")} }
                                        }
                                    }
                                }
                            }
                        },
                        Some(Err(err)) => rsx! {
                            p { class: "text-xs text-ui-error", "Could not suggest locations: {err}" }
                        },
                        _ => rsx! {},
                    }
                }
            }

            match containers() {
                None => rsx! {
                    p { class: "text-ui-text-dim", "Loading containers…" }
                },
                Some(Err(err)) => rsx! {
                    p { class: "text-ui-error", "{err}" }
                },
                Some(Ok(list)) => rsx! {
                    select {
                        aria_label: "Location",
                        class: "bg-ui-bg-dim border border-ui-bg-dim rounded-lg px-3 py-2.5 text-ui-text focus:outline-none focus:ring-2 focus:ring-ui-secondary",
                        disabled,
                        onchange: move |e| on_change.call(e.value().parse().ok()),
                        option { value: "", selected: selected.is_none(), "— None (top level) —" }
                        for row in list.iter() {
                            option {
                                key: "{row.id}",
                                value: "{row.id}",
                                selected: selected == Some(row.id),
                                "{row.name}"
                            }
                        }
                    }
                    if list.is_empty() {
                        p { class: "text-xs text-ui-text-dim",
                            "No containers yet. Mark an asset as a container to store others in it."
                        }
                    }
                },
            }
        }
    }
}

async fn pause() {
    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::TimeoutFuture::new(TYPING_PAUSE_MS).await;
}
