use dioxus::prelude::*;

use super::recent_store::{remember_recent, RecentBrief};
use super::suggest_details::{stop_suggesting, Edited, SuggestDetails};
use super::tag_picker::{unfinished_tag, TagPicker};
use crate::api_client::{self, CreateAssetRequest};
use crate::Route;

#[component]
pub fn NewAsset(tenant_id: i64) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();

    let mut name = use_signal(String::new);
    let mut description = use_signal(String::new);
    let mut location_sel = use_signal(String::new);
    let mut is_container = use_signal(|| false);
    let mut tags = use_signal(Vec::<String>::new);
    let tag_text = use_signal(String::new);
    let mut edited = use_signal(Edited::default);
    let suggesting = use_signal(|| None);
    let mut flash = use_signal(|| Option::<String>::None);
    let mut last_created = use_signal(|| Option::<(i64, i64)>::None);
    let mut busy = use_signal(|| false);
    let mut list_gen = use_signal(|| 0u32);

    let containers = use_resource(move || {
        let _ = list_gen();
        let base = api_base();
        let token = auth_token();
        let tid = tenant_id;
        async move {
            let mut assets = api_client::list_assets(&base, tid, token.as_deref()).await?;
            assets.retain(|asset| asset.is_container);
            Ok::<_, String>(assets)
        }
    });

    rsx! {
        div {
            class: "max-w-lg mx-auto px-4 py-8 space-y-8",

            div {
                class: "space-y-1",
                h1 { class: "text-2xl font-semibold text-ui-text tracking-tight", "New asset" }
                p { class: "text-sm text-ui-text-muted",
                    "Only the name is required. Pick the container it is stored in, or leave it at the top level."
                }
            }

            div {
                class: "rounded-xl border border-ui-bg-dim bg-ui-bg-accent p-6 space-y-5",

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
                    span { "Location" }
                    match containers() {
                        None => rsx! {
                            p { class: "text-sm text-ui-text-dim", "Loading containers…" }
                        },
                        Some(Err(err)) => rsx! {
                            p { class: "text-sm text-ui-error", "{err}" }
                        },
                        Some(Ok(list)) => rsx! {
                            select {
                                aria_label: "Location",
                                class: "bg-ui-bg-dim border border-ui-bg-dim rounded-lg px-3 py-2.5 text-ui-text focus:outline-none focus:ring-2 focus:ring-ui-secondary",
                                value: "{location_sel}",
                                onchange: move |e| *location_sel.write() = e.value(),
                                option { value: "", "— None (top level) —" }
                                for row in list.iter() {
                                    option {
                                        key: "{row.id}",
                                        value: "{row.id}",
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
                            let parent_id = match location_sel().trim() {
                                "" => None,
                                s => match s.parse::<i64>() {
                                    Ok(id) => Some(id),
                                    Err(_) => {
                                        flash.set(Some("Choose a location from the list.".into()));
                                        return;
                                    }
                                },
                            };
                            let body = CreateAssetRequest {
                                name: n,
                                description: description(),
                                parent_id,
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
                            spawn(async move {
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
                                        last_created.set(Some((asset.tenant_id, asset.id)));
                                        flash.set(Some(format!("Created “{}”.", asset.name)));
                                        name.write().clear();
                                        description.write().clear();
                                        location_sel.write().clear();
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
