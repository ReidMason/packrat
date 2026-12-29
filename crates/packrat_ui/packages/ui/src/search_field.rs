use dioxus::prelude::*;

use crate::{Icon, Shape};

/// Searches as the person types, so it has no button.
#[component]
pub fn SearchField(
    label: String,
    value: ReadSignal<String>,
    oninput: EventHandler<String>,
) -> Element {
    rsx! {
        div {
            role: "search",
            class: "relative",
            span {
                class: "pointer-events-none absolute inset-y-0 left-4 flex items-center text-muted-foreground",
                Icon { shape: Shape::Search }
            }
            input {
                class: "h-12 w-full rounded-well border border-input bg-field pr-14 pl-12 text-base [&::-webkit-search-cancel-button]:hidden placeholder:text-muted-foreground focus-ring",
                r#type: "search",
                autocomplete: "off",
                aria_label: "{label}",
                placeholder: "{label}",
                value: "{value}",
                oninput: move |e| oninput.call(e.value()),
            }
            if !value.read().is_empty() {
                button {
                    r#type: "button",
                    class: "absolute inset-y-1 right-1 flex w-10 items-center justify-center rounded-full text-muted-foreground focus-ring focus-visible:-outline-offset-2 hover:bg-accent hover:text-foreground motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow",
                    aria_label: "Clear search",
                    onclick: move |_| oninput.call(String::new()),
                    Icon { shape: Shape::Close, class: "size-4" }
                }
            }
        }
    }
}
