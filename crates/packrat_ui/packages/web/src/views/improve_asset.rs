use dioxus::prelude::*;

use super::location_picker::{LocationChoice, LocationPicker};
use super::tag_picker::{contains, find, NewBadge};
use crate::api_client::{
    self, AssetDto, AssetImprovementsDto, ExpectedAsset, SearchTagsRequest, UpdateAssetRequest,
};

/// The suggestions a person wants to keep. `location` is `None` until they pick one.
#[derive(Debug, Clone, Default, PartialEq)]
struct Accepted {
    description: bool,
    tags: Vec<String>,
    location: Option<Option<i64>>,
}

/// Suggests a description, more tags and a location for an existing asset. Nothing is saved until
/// a person accepts something and saves. `on_change` asks for the asset to be loaded again.
#[component]
pub fn ImproveAsset(asset: ReadSignal<AssetDto>, on_change: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let mut open = use_signal(|| false);
    let mut suggesting = use_signal(|| false);
    let mut suggested = use_signal(|| Option::<Result<AssetImprovementsDto, String>>::None);
    let mut accepted = use_signal(Accepted::default);
    let mut saving = use_signal(|| false);
    let mut saved = use_signal(|| Option::<Result<(), String>>::None);
    let mut list_gen = use_signal(|| 0u32);

    let tenant_id = use_memo(move || asset.read().tenant_id);
    let asset_id = use_memo(move || asset.read().id);
    let has_model = use_resource(move || async move {
        api_client::fetch_features(&api_base(), auth_token().as_deref())
            .await
            .is_ok_and(|features| features.suggest_details)
    });

    let left = use_memo(move || match &*suggested.read() {
        Some(Ok(suggested)) => not_yet_applied(suggested, &asset.read()),
        _ => AssetImprovementsDto::default(),
    });
    let changes = use_memo(move || accepted_changes(&accepted.read(), &left.read(), &asset.read()));

    let known_tags = use_resource(move || async move {
        if left.read().tags.is_empty() {
            return None;
        }
        let all = SearchTagsRequest { prefix: None };
        api_client::search_tags(&api_base(), tenant_id(), &all, auth_token().as_deref())
            .await
            .ok()
    });
    let is_new = move |name: &str| matches!(&*known_tags.read(), Some(Some(known)) if find(known, name).is_none());

    let location = use_memo(move || asset.read().parent_id);
    let location_name = use_resource(move || async move {
        let Some(id) = location() else {
            return "Not stored in anything".to_string();
        };
        let loaded =
            api_client::get_asset(&api_base(), tenant_id(), id, auth_token().as_deref()).await;
        loaded.map_or_else(|e| format!("Could not load it: {e}"), |found| found.name)
    });
    let choice = use_memo(move || {
        let picked = accepted.read().location;
        LocationChoice::Picked(picked.unwrap_or(location()))
    });
    let name = use_memo(move || asset.read().name.clone());
    let description = use_memo(move || {
        let suggested = left.read().description.clone();
        suggested
            .filter(|_| accepted.read().description)
            .or_else(|| asset.read().description.clone())
            .unwrap_or_default()
    });
    let tags = use_memo(move || {
        let mut tags: Vec<String> = asset.read().tags.iter().map(|t| t.name.clone()).collect();
        tags.extend(accepted_tags(&accepted.read(), &left.read()));
        tags
    });

    let suggest = move |_| {
        open.set(true);
        saved.set(None);
        if has_model() != Some(true) {
            return;
        }
        suggesting.set(true);
        suggested.set(None);
        accepted.with_mut(|accepted| {
            accepted.description = false;
            accepted.tags.clear();
        });
        spawn(async move {
            let result = api_client::suggest_for_asset(
                &api_base(),
                tenant_id(),
                asset_id(),
                auth_token().as_deref(),
            )
            .await;
            suggested.set(Some(result));
            suggesting.set(false);
        });
    };

    let save = move |_| {
        let Some(body) = changes() else { return };
        saving.set(true);
        saved.set(None);
        spawn(async move {
            let result = api_client::update_asset(
                &api_base(),
                tenant_id(),
                asset_id(),
                &body,
                auth_token().as_deref(),
            )
            .await;
            if result.is_ok() {
                accepted.set(Accepted::default());
            }
            saved.set(Some(result));
            saving.set(false);
            list_gen += 1;
            on_change.call(());
        });
    };

    let help = match (has_model(), asset.read().has_photo) {
        (Some(true), true) => "Uses the photo to suggest a description and tags, and finds a location that fits. Nothing changes until you save.",
        (Some(true), false) => "Uses the name and description to suggest a better description and tags, and finds a location that fits. Nothing changes until you save.",
        _ => "Finds a location that fits this asset. Nothing changes until you save.",
    };
    let current_description = asset.read().description.clone();
    let current_tags: Vec<String> = asset.read().tags.iter().map(|t| t.name.clone()).collect();

    rsx! {
        div {
            class: "pt-2 border-t border-ui-bg-dim space-y-3",
            div {
                class: "flex items-center justify-between gap-3",
                h2 { class: "text-sm font-semibold text-ui-text", "Suggestions" }
                if open() {
                    button {
                        r#type: "button",
                        class: "text-sm font-medium text-ui-primary hover:underline disabled:opacity-50",
                        disabled: saving(),
                        onclick: move |_| {
                            open.set(false);
                            accepted.set(Accepted::default());
                            saved.set(None);
                        },
                        "Close"
                    }
                }
            }
            p { class: "text-xs text-ui-text-muted leading-relaxed", "{help}" }

            if !open() || has_model() == Some(true) {
                button {
                    r#type: "button",
                    class: "rounded-lg border border-ui-bg-dim px-4 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-dim disabled:opacity-50",
                    disabled: has_model().is_none() || suggesting() || saving(),
                    onclick: suggest,
                    if suggesting() {
                        "Suggesting…"
                    } else if suggested.read().is_some() {
                        "Suggest again"
                    } else {
                        "Suggest"
                    }
                }
            }

            if open() {
                if has_model() == Some(true) {
                    div {
                        role: "status",
                        class: "text-xs text-ui-text-muted",
                        match &*suggested.read() {
                            _ if suggesting() => rsx! { "This can take a while. You can pick a location in the meantime." },
                            Some(Err(err)) => rsx! {
                                span { class: "text-ui-error", "{err}" }
                            },
                            Some(Ok(_)) if *left.read() == AssetImprovementsDto::default() => rsx! {
                                "No other description or tags to suggest."
                            },
                            _ => rsx! {},
                        }
                    }
                }

                if let Some(text) = left.read().description.clone() {
                    Comparison {
                        title: "Description",
                        current: rsx! {
                            p { class: "whitespace-pre-wrap break-words",
                                if let Some(current) = &current_description { "{current}" } else { "No description yet" }
                            }
                        },
                        label {
                            class: "flex items-start gap-3 text-ui-text",
                            input {
                                r#type: "checkbox",
                                class: "mt-1 accent-ui-primary",
                                aria_label: "Use the suggested description",
                                checked: accepted.read().description,
                                disabled: saving(),
                                onchange: move |e| accepted.write().description = e.checked(),
                            }
                            span { class: "min-w-0 whitespace-pre-wrap break-words", "{text}" }
                        }
                    }
                }

                if !left.read().tags.is_empty() {
                    Comparison {
                        title: "Tags",
                        current: rsx! {
                            p { class: "break-words",
                                if current_tags.is_empty() { "No tags yet" } else { {current_tags.join(", ")} }
                            }
                        },
                        ul {
                            class: "flex flex-col gap-2",
                            for tag in left.read().tags.iter().cloned() {
                                li {
                                    key: "{tag}",
                                    label {
                                        class: "flex items-center gap-3 text-ui-text",
                                        input {
                                            r#type: "checkbox",
                                            class: "accent-ui-primary",
                                            checked: contains(&accepted.read().tags, &tag),
                                            disabled: saving(),
                                            onchange: {
                                                let tag = tag.clone();
                                                move |e: FormEvent| {
                                                    let mut accepted = accepted.write();
                                                    accepted.tags.retain(|kept| *kept != tag);
                                                    if e.checked() {
                                                        accepted.tags.push(tag.clone());
                                                    }
                                                }
                                            },
                                        }
                                        span { class: "min-w-0 break-words", "Add {tag}" }
                                        if is_new(&tag) {
                                            NewBadge {}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                Comparison {
                    title: "Location",
                    current: rsx! {
                        p { class: "break-words",
                            {location_name().unwrap_or_else(|| "Loading…".to_string())}
                        }
                        if accepted.read().location.is_some() {
                            button {
                                r#type: "button",
                                class: "mt-1 text-left font-medium text-ui-primary hover:underline disabled:opacity-50",
                                disabled: saving(),
                                onclick: move |_| accepted.write().location = None,
                                "Keep this location"
                            }
                        }
                    },
                    LocationPicker {
                        tenant_id,
                        asset_id: Some(asset_id()),
                        name,
                        description,
                        tags,
                        choice,
                        on_change: move |choice: LocationChoice| {
                            let picked = Some(choice.id()).filter(|picked| *picked != location());
                            accepted.write().location = picked;
                        },
                        preselect: false,
                        refresh: list_gen,
                        disabled: saving,
                    }
                }

                button {
                    r#type: "button",
                    class: "rounded-lg bg-ui-primary text-ui-bg px-4 py-2 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                    disabled: saving() || changes.read().is_none(),
                    onclick: save,
                    if saving() { "Saving…" } else { "Save accepted suggestions" }
                }
                match &*saved.read() {
                    Some(Ok(())) => rsx! {
                        p { role: "status", class: "text-sm text-ui-text-muted", "Saved." }
                    },
                    Some(Err(err)) => rsx! {
                        p { role: "alert", class: "text-sm text-ui-error", "Could not save the suggestions. {err}" }
                    },
                    None => rsx! {},
                }
            }
        }
    }
}

#[component]
fn Comparison(title: String, current: Element, children: Element) -> Element {
    rsx! {
        section {
            aria_label: "{title}",
            class: "rounded-lg border border-ui-bg-dim bg-ui-bg-dim/30 p-4 space-y-3 text-sm",
            h3 { class: "font-medium text-ui-text", "{title}" }
            div {
                class: "grid gap-4 sm:grid-cols-2",
                div {
                    class: "min-w-0 space-y-1 text-ui-text-muted",
                    p { class: "text-xs", "Now" }
                    {current}
                }
                div {
                    class: "min-w-0 space-y-1",
                    p { class: "text-xs text-ui-text-muted", "Suggested" }
                    {children}
                }
            }
        }
    }
}

/// Drops suggestions the asset has caught up with since they were made.
fn not_yet_applied(suggested: &AssetImprovementsDto, asset: &AssetDto) -> AssetImprovementsDto {
    let description = suggested.description.clone();
    let tags = suggested.tags.iter();
    AssetImprovementsDto {
        description: description.filter(|_| suggested.description != asset.description),
        tags: tags
            .filter(|tag| find(&asset.tags, tag).is_none())
            .cloned()
            .collect(),
    }
}

fn accepted_tags(accepted: &Accepted, left: &AssetImprovementsDto) -> Vec<String> {
    let tags = left.tags.iter();
    tags.filter(|tag| contains(&accepted.tags, tag))
        .cloned()
        .collect()
}

/// Only names what was accepted, so everything else about the asset stays as it is by then.
fn accepted_changes(
    accepted: &Accepted,
    left: &AssetImprovementsDto,
    asset: &AssetDto,
) -> Option<UpdateAssetRequest> {
    let description = left.description.clone().filter(|_| accepted.description);
    let parent_id = accepted.location.filter(|to| *to != asset.parent_id);
    let changes = UpdateAssetRequest {
        expected: ExpectedAsset {
            description: description.is_some().then(|| asset.description.clone()),
            parent_id: parent_id.is_some().then_some(asset.parent_id),
        },
        description,
        parent_id,
        add_tags: accepted_tags(accepted, left),
        ..Default::default()
    };
    (changes != UpdateAssetRequest::default()).then_some(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_client::TagDto;

    fn drill() -> AssetDto {
        AssetDto {
            id: 1,
            tenant_id: 1,
            name: "Drill".into(),
            description: Some("Blue".into()),
            parent_id: Some(7),
            is_container: false,
            has_photo: false,
            created: String::new(),
            deleted: None,
            tags: vec![TagDto {
                id: 1,
                name: "Tool".into(),
            }],
        }
    }

    fn suggested(description: &str, tags: &[&str]) -> AssetImprovementsDto {
        AssetImprovementsDto {
            description: Some(description.into()),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
        }
    }

    #[test]
    fn suggestions_the_asset_already_has_are_dropped() {
        assert_eq!(
            not_yet_applied(&suggested("Blue", &["TOOL", "Electric"]), &drill()),
            AssetImprovementsDto {
                description: None,
                tags: vec!["Electric".into()],
            }
        );
    }

    #[test]
    fn nothing_accepted_is_nothing_to_save() {
        let left = suggested("Cordless", &["Electric"]);
        let same_place = Accepted {
            location: Some(Some(7)),
            ..Accepted::default()
        };

        assert_eq!(
            accepted_changes(&Accepted::default(), &left, &drill()),
            None
        );
        assert_eq!(accepted_changes(&same_place, &left, &drill()), None);
    }

    #[test]
    fn only_accepted_suggestions_are_sent_with_the_values_they_replace() {
        let left = suggested("Cordless", &["Electric", "Metal"]);
        let one_tag = Accepted {
            tags: vec!["Metal".into(), "Gone".into()],
            ..Accepted::default()
        };
        let the_rest = Accepted {
            description: true,
            location: Some(None),
            ..Accepted::default()
        };

        assert_eq!(
            accepted_changes(&one_tag, &left, &drill()),
            Some(UpdateAssetRequest {
                add_tags: vec!["Metal".into()],
                ..Default::default()
            })
        );
        assert_eq!(
            accepted_changes(&the_rest, &left, &drill()),
            Some(UpdateAssetRequest {
                description: Some("Cordless".into()),
                parent_id: Some(None),
                expected: ExpectedAsset {
                    description: Some(Some("Blue".into())),
                    parent_id: Some(Some(7)),
                },
                ..Default::default()
            })
        );
    }
}
