use dioxus::prelude::*;

use ui::CONTROL;

use crate::api_client::{self, AssetDto, SuggestLocationsRequest};
use crate::timer::{pause, within};

const TYPING_PAUSE_MS: u32 = 250;
const GIVE_UP_AFTER_MS: u32 = 10_000;
const TOO_SLOW: &str = "the server took too long to reply";

/// The location to save with, and whether a person chose it. `None` inside is no location.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LocationChoice {
    /// Follows the best suggestion.
    Suggested(Option<i64>),
    /// Chosen by a person, so suggestions never replace it.
    Picked(Option<i64>),
}

impl Default for LocationChoice {
    fn default() -> Self {
        Self::Suggested(None)
    }
}

impl LocationChoice {
    pub fn id(self) -> Option<i64> {
        match self {
            Self::Suggested(id) | Self::Picked(id) => id,
        }
    }

    fn follow(self, best: Option<i64>) -> Self {
        match self {
            Self::Suggested(_) => Self::Suggested(best),
            Self::Picked(_) => self,
        }
    }
}

/// Picks a location, offering the best matches for the details so far above the full list of
/// containers. Saves nothing: `on_change` gets each new choice, including the best suggestion
/// while nobody has picked. Turn `preselect` off to only change when a person picks. Nothing is
/// preselected while `disabled`. `on_waiting` says whether the first ranking is still to come. Give `asset_id` for an existing asset, and change `refresh` when
/// the workspace's assets change.
#[component]
pub fn LocationPicker(
    tenant_id: ReadSignal<i64>,
    #[props(default)] asset_id: ReadSignal<Option<i64>>,
    name: ReadSignal<String>,
    description: ReadSignal<String>,
    tags: ReadSignal<Vec<String>>,
    choice: ReadSignal<LocationChoice>,
    on_change: EventHandler<LocationChoice>,
    #[props(default)] on_waiting: EventHandler<bool>,
    #[props(default = true)] preselect: bool,
    #[props(default)] refresh: ReadSignal<u32>,
    #[props(default)] disabled: ReadSignal<bool>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let mut containers = use_resource(move || async move {
        refresh();
        let own_id = asset_id();
        let (base, token) = (api_base(), auth_token());
        let listing = api_client::list_assets(&base, tenant_id(), token.as_deref());
        let assets = within(GIVE_UP_AFTER_MS, listing)
            .await
            .unwrap_or_else(|| Err(TOO_SLOW.into()))?;
        Ok::<_, String>(usable_containers(assets, own_id))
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
            return None;
        }
        pause(TYPING_PAUSE_MS).await;
        let ranking = api_client::suggest_locations(&base, tenant_id, &details, token.as_deref());
        let ranked = within(GIVE_UP_AFTER_MS, ranking)
            .await
            .unwrap_or_else(|| Err(TOO_SLOW.into()));
        Some((details, ranked))
    });

    let has_containers =
        use_memo(move || matches!(&*containers.read(), Some(Ok(list)) if !list.is_empty()));

    let waiting = use_memo(move || match &*containers.read() {
        None => true,
        Some(Err(_)) => false,
        Some(Ok(list)) => {
            let ranked_once = matches!(&*suggestions.read(), Some(Some(_)));
            !list.is_empty() && !details.read().is_blank() && !ranked_once
        }
    });

    use_effect(use_reactive!(|preselect| {
        if !preselect || disabled() {
            return;
        }
        let details = details();
        let best = match suggestions() {
            _ if details.is_blank() || !has_containers() => Some(None),
            Some(Some((ranked_for, ranked))) if ranked_for == details => {
                Some(ranked.ok().and_then(|list| list.first().map(|s| s.id)))
            }
            _ => None,
        };
        if let Some(best) = best {
            let followed = choice().follow(best);
            if followed != choice() {
                on_change.call(followed);
            }
        }
        on_waiting.call(waiting());
    }));

    let selected = choice().id();
    let is_suggested = |id| choice() == LocationChoice::Suggested(Some(id));
    let ranked = suggestions().flatten().map(|(_, ranked)| ranked);
    let unlisted: Vec<_> = match (&ranked, containers()) {
        (Some(Ok(ranked)), Some(Ok(list))) => ranked
            .iter()
            .filter(|s| !list.iter().any(|row| row.id == s.id))
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    let unavailable = match (choice(), containers()) {
        (LocationChoice::Picked(Some(id)), Some(Ok(list))) => {
            let listed =
                list.iter().any(|row| row.id == id) || unlisted.iter().any(|row| row.id == id);
            (!listed).then_some(id)
        }
        _ => None,
    };

    rsx! {
        div {
            class: "flex flex-col gap-2 text-sm text-muted-foreground",
            span { class: "font-medium text-foreground", "Location" }

            if has_containers() {
                div {
                    class: "flex flex-col gap-2",
                    aria_live: "polite",
                    match ranked {
                        None if waiting() => rsx! {
                            p { class: "text-xs", "Finding the best match…" }
                        },
                        Some(Ok(list)) if list.is_empty() => rsx! {
                            p { class: "text-xs", "No good match. Choose a container, or leave it blank." }
                        },
                        Some(Ok(list)) => rsx! {
                            p { class: "text-xs", "Best matches" }
                            ul {
                                class: "flex flex-col gap-2",
                                for suggestion in list {
                                    li {
                                        key: "{suggestion.id}",
                                        button {
                                            r#type: "button",
                                            class: "w-full rounded-control border border-input bg-field px-3 py-2 text-left focus-ring hover:bg-accent aria-pressed:border-primary aria-pressed:bg-accent aria-pressed:inset-ring aria-pressed:inset-ring-primary disabled:cursor-not-allowed disabled:opacity-60 motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow",
                                            aria_pressed: selected == Some(suggestion.id),
                                            disabled: disabled(),
                                            onclick: move |_| {
                                                let listed = matches!(
                                                    &*containers.peek(),
                                                    Some(Ok(list)) if list.iter().any(|row| row.id == suggestion.id)
                                                );
                                                if !listed {
                                                    containers.restart();
                                                }
                                                on_change.call(LocationChoice::Picked(Some(suggestion.id)));
                                            },
                                            span {
                                                class: "flex items-center gap-2 font-medium text-foreground",
                                                span { class: "min-w-0 break-words", "{suggestion.name}" }
                                                if is_suggested(suggestion.id) {
                                                    span {
                                                        class: "shrink-0 rounded-full bg-tint px-2 py-0.5 text-xs font-medium text-tint-foreground",
                                                        "Suggested"
                                                    }
                                                }
                                            }
                                            span { class: "block break-words text-xs", {suggestion.reasons.join(" · ")} }
                                        }
                                    }
                                }
                            }
                        },
                        Some(Err(err)) => rsx! {
                            p { class: "text-xs text-destructive", "Could not suggest locations: {err}" }
                        },
                        _ => rsx! {},
                    }
                }
            }

            match containers() {
                None => rsx! {
                    p { "Loading containers…" }
                },
                Some(Err(err)) => rsx! {
                    p { class: "text-destructive", "Could not load containers: {err}" }
                    if selected.is_none() {
                        p { "No location is chosen." }
                    }
                },
                Some(Ok(list)) => rsx! {
                    select {
                        aria_label: "Location",
                        class: CONTROL,
                        disabled: disabled(),
                        onchange: move |e| on_change.call(LocationChoice::Picked(e.value().parse().ok())),
                        option { value: "", selected: selected.is_none(), "— None (top level) —" }
                        if let Some(id) = unavailable {
                            option {
                                value: "{id}",
                                disabled: true,
                                selected: true,
                                "— No longer available —"
                            }
                        }
                        for row in list.iter() {
                            option {
                                key: "{row.id}",
                                value: "{row.id}",
                                selected: selected == Some(row.id),
                                "{row.name}"
                            }
                        }
                        for row in unlisted {
                            option {
                                key: "{row.id}",
                                value: "{row.id}",
                                selected: selected == Some(row.id),
                                "{row.name}"
                            }
                        }
                    }
                    if unavailable.is_some() {
                        p { class: "text-destructive",
                            "The chosen location was removed or is no longer a container. Choose another."
                        }
                    }
                    if list.is_empty() {
                        p { class: "text-xs",
                            "No containers yet. Mark an asset as a container to store others in it."
                        }
                    }
                },
            }
        }
    }
}

/// Leaves out the asset being placed and everything inside it.
fn usable_containers(assets: Vec<AssetDto>, own_id: Option<i64>) -> Vec<AssetDto> {
    let mut unusable: Vec<i64> = own_id.into_iter().collect();
    let mut next = 0;
    while let Some(&holder) = unusable.get(next) {
        let held = assets.iter().filter(|a| a.parent_id == Some(holder));
        unusable.extend(held.map(|a| a.id));
        next += 1;
    }
    assets
        .into_iter()
        .filter(|a| a.is_container && !unusable.contains(&a.id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::usable_containers;
    use super::LocationChoice::{self, Picked, Suggested};
    use crate::api_client::AssetDto;

    fn asset(id: i64, parent_id: Option<i64>, is_container: bool) -> AssetDto {
        AssetDto {
            id,
            tenant_id: 1,
            name: format!("Asset {id}"),
            description: None,
            parent_id,
            is_container,
            has_photo: false,
            created: String::new(),
            deleted: None,
            tags: vec![],
        }
    }

    #[test]
    fn an_asset_cannot_be_placed_in_itself_or_anything_inside_it() {
        let assets = vec![
            asset(4, Some(3), true),
            asset(1, None, true),
            asset(2, Some(1), true),
            asset(3, Some(2), true),
            asset(5, Some(1), true),
            asset(6, None, false),
        ];
        let ids = |own_id| -> Vec<i64> {
            let usable = usable_containers(assets.clone(), own_id);
            usable.iter().map(|a| a.id).collect()
        };

        assert_eq!(ids(Some(2)), [1, 5]);
        assert_eq!(ids(None), [4, 1, 2, 3, 5]);
    }

    #[test]
    fn a_suggested_location_follows_the_best_match() {
        assert_eq!(
            LocationChoice::default().follow(Some(1)),
            Suggested(Some(1))
        );
        assert_eq!(Suggested(Some(1)).follow(Some(2)), Suggested(Some(2)));
        assert_eq!(Suggested(Some(1)).follow(None), Suggested(None));
    }

    #[test]
    fn a_picked_location_stays_picked() {
        assert_eq!(Picked(Some(1)).follow(Some(2)), Picked(Some(1)));
        assert_eq!(Picked(None).follow(Some(2)), Picked(None));
    }
}
