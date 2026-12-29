use dioxus::prelude::*;

use ui::{Icon, Shape, CONTROL};

use crate::api_client::{self, SearchTagsRequest, TagDto};

const OFFERED: usize = 6;

/// Picks tags by name, marking those the workspace does not have yet. Saves nothing itself:
/// `on_change` gets the whole new list. The caller owns `text`, so it can call
/// [`unfinished_tag`] before saving, and changes `refresh` when it has saved new tags.
#[component]
pub fn TagPicker(
    tenant_id: ReadSignal<i64>,
    tags: Vec<String>,
    text: Signal<String>,
    on_change: EventHandler<Vec<String>>,
    #[props(default)] disabled: bool,
    #[props(default)] refresh: ReadSignal<u32>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut open = use_signal(|| false);
    let mut highlighted = use_signal(|| Option::<usize>::None);

    let mut existing = use_resource(move || async move {
        refresh();
        let base = api_base();
        let token = auth_token();
        let all = SearchTagsRequest { prefix: None };
        api_client::search_tags(&base, tenant_id(), &all, token.as_deref()).await
    });

    let loaded = existing();
    let known: Option<&[TagDto]> = match &loaded {
        Some(Ok(list)) => Some(list),
        _ => None,
    };
    let typed = text().trim().to_string();
    let mut options = offered_tags(known.unwrap_or_default(), &tags, &typed);
    let can_add = !typed.is_empty()
        && !contains(&tags, &typed)
        && find(known.unwrap_or_default(), &typed).is_none();
    let add_option = can_add.then(|| {
        options.push(typed.clone());
        options.len() - 1
    });
    let showing = open() && !disabled && !options.is_empty();
    let is_new = |name: &str| known.is_some_and(|known| find(known, name).is_none());

    let add = {
        let tags = tags.clone();
        let known = known.unwrap_or_default().to_vec();
        use_callback(move |name: String| {
            text.set(String::new());
            open.set(false);
            highlighted.set(None);
            if !contains(&tags, &name) {
                let name = find(&known, &name).map_or(name, |tag| tag.name.clone());
                let mut tags = tags.clone();
                tags.push(name);
                on_change.call(tags);
            }
        })
    };

    rsx! {
        div {
            class: "flex flex-col gap-2 text-sm",

            if !tags.is_empty() {
                ul {
                    class: "flex flex-wrap gap-2",
                    for name in tags.iter().cloned() {
                        li {
                            key: "{name}",
                            class: "inline-flex max-w-full items-center gap-1.5 rounded-full border border-border bg-well py-0.5 pr-0.5 pl-3 text-xs font-medium",
                            span { class: "truncate", "{name}" }
                            if is_new(&name) {
                                NewBadge {}
                            }
                            button {
                                r#type: "button",
                                class: "flex size-7 shrink-0 items-center justify-center rounded-full text-muted-foreground focus-ring focus-visible:-outline-offset-2 hover:bg-accent hover:text-foreground motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow",
                                aria_label: "Remove tag {name}",
                                disabled,
                                onclick: {
                                    let mut left = tags.clone();
                                    left.retain(|tag| *tag != name);
                                    move |_| on_change.call(left.clone())
                                },
                                Icon { shape: Shape::Close, class: "size-3.5" }
                            }
                        }
                    }
                }
            }

            div {
                class: "relative",
                input {
                    class: CONTROL,
                    role: "combobox",
                    aria_label: "Add a tag",
                    aria_autocomplete: "list",
                    aria_expanded: showing,
                    aria_controls: "tag-options",
                    aria_activedescendant: highlighted().filter(|_| showing).map(|i| format!("tag-option-{i}")),
                    placeholder: "Search tags or type a new one",
                    autocomplete: "off",
                    disabled,
                    value: "{text}",
                    onfocus: move |_| {
                        open.set(true);
                        existing.restart();
                    },
                    onclick: move |_| open.set(true),
                    onblur: move |_| {
                        open.set(false);
                        highlighted.set(None);
                    },
                    oninput: move |e| {
                        text.set(e.value());
                        open.set(true);
                        highlighted.set(None);
                    },
                    onkeydown: {
                        let options = options.clone();
                        move |e: KeyboardEvent| match e.key() {
                            Key::Enter => {
                                e.prevent_default();
                                let picked = highlighted().filter(|_| showing);
                                let name = picked
                                    .and_then(|i| options.get(i).cloned())
                                    .unwrap_or_else(|| text().trim().to_string());
                                if !name.is_empty() {
                                    add.call(name);
                                }
                            }
                            Key::ArrowDown | Key::ArrowUp if !options.is_empty() => {
                                e.prevent_default();
                                let last = options.len() - 1;
                                let next = match (highlighted(), e.key()) {
                                    (Some(i), Key::ArrowDown) if i < last => i + 1,
                                    (Some(i), Key::ArrowUp) if i > 0 => i - 1,
                                    (_, Key::ArrowDown) => 0,
                                    _ => last,
                                };
                                open.set(true);
                                highlighted.set(Some(next));
                            }
                            Key::Escape => {
                                open.set(false);
                                highlighted.set(None);
                            }
                            _ => {}
                        }
                    },
                }

                // An overlay, because closing an in-flow list on blur moves whatever is being clicked.
                if showing {
                    ul {
                        id: "tag-options",
                        role: "listbox",
                        aria_label: "Tags",
                        class: "absolute inset-x-0 top-full z-10 mt-1 rounded-well bg-popover p-1.5 shadow-overlay motion-safe:transition-[opacity,translate] motion-safe:duration-overlay-in motion-safe:ease-flow motion-safe:starting:-translate-y-1 motion-safe:starting:opacity-0",
                        onmousedown: move |e| e.prevent_default(),
                        for (i , name) in options.iter().cloned().enumerate() {
                            li {
                                key: "{i}-{name}",
                                id: "tag-option-{i}",
                                role: "option",
                                aria_selected: highlighted() == Some(i),
                                class: "flex cursor-pointer items-center gap-2 rounded-control px-3 py-2 hover:bg-accent aria-selected:bg-accent",
                                onclick: {
                                    let name = name.clone();
                                    move |_| add.call(name.clone())
                                },
                                if add_option == Some(i) {
                                    span { class: "truncate", "Add “{name}”" }
                                    if is_new(&name) {
                                        NewBadge {}
                                    }
                                } else {
                                    span { class: "truncate", "{name}" }
                                }
                            }
                        }
                    }
                }
            }

            if let Some(Err(err)) = &loaded {
                p { class: "text-xs text-destructive", "Could not load existing tags: {err}" }
            }
        }
    }
}

#[component]
pub fn NewBadge() -> Element {
    rsx! {
        span {
            class: "shrink-0 rounded-full bg-tint px-2 py-0.5 text-xs font-medium text-tint-foreground",
            "New"
        }
    }
}

/// What to tell someone who is saving with a tag typed but not added.
pub fn unfinished_tag(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| format!("Add the tag “{text}” or clear it before saving."))
}

fn normalized(name: &str) -> String {
    name.trim().to_lowercase()
}

pub fn contains(tags: &[String], name: &str) -> bool {
    tags.iter().any(|tag| normalized(tag) == normalized(name))
}

pub fn find<'a>(known: &'a [TagDto], name: &str) -> Option<&'a TagDto> {
    known
        .iter()
        .find(|tag| normalized(&tag.name) == normalized(name))
}

fn offered_tags(known: &[TagDto], picked: &[String], typed: &str) -> Vec<String> {
    let typed = normalized(typed);
    let mut matches: Vec<&TagDto> = known
        .iter()
        .filter(|tag| normalized(&tag.name).contains(&typed) && !contains(picked, &tag.name))
        .collect();
    matches.sort_by_key(|tag| !normalized(&tag.name).starts_with(&typed));
    matches
        .into_iter()
        .take(OFFERED)
        .map(|tag| tag.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(names: &[&str]) -> Vec<TagDto> {
        names
            .iter()
            .enumerate()
            .map(|(id, name)| TagDto {
                id: id as i64,
                name: name.to_string(),
            })
            .collect()
    }

    #[test]
    fn offers_unpicked_matches_with_prefixes_first() {
        let known = known(&["Hand tool", "Metal", "Tool", "Toolbox"]);
        let picked = ["tool".to_string()];

        assert_eq!(
            offered_tags(&known, &picked, " TOO "),
            ["Toolbox", "Hand tool"]
        );
        assert_eq!(
            offered_tags(&known, &picked, ""),
            ["Hand tool", "Metal", "Toolbox"]
        );
    }

    #[test]
    fn finds_an_existing_tag_whatever_its_case_or_padding() {
        let known = known(&["Électrique"]);

        assert_eq!(find(&known, " éLECTRIQUE "), Some(&known[0]));
        assert_eq!(find(&known, "électr"), None);
    }
}
