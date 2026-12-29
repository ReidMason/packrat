use dioxus::prelude::*;

use crate::{Icon, Shape};

#[component]
pub fn EmptyState(
    shape: Shape,
    title: String,
    description: Option<String>,
    action: Option<Element>,
) -> Element {
    rsx! {
        div {
            class: "flex flex-col items-center gap-5 rounded-well bg-well px-6 py-12 text-center",
            div {
                aria_hidden: true,
                class: "relative isolate flex size-20 items-center justify-center text-tint-foreground",
                span { class: "absolute inset-1 -z-10 -translate-x-3 -rotate-12 rounded-well bg-tint/50" }
                span { class: "absolute inset-1 -z-10 translate-x-3 rotate-12 rounded-well bg-tint/50" }
                span { class: "absolute inset-0 -z-10 rounded-card bg-tint" }
                Icon { shape, class: "size-8" }
            }
            div {
                class: "grid max-w-sm justify-items-center gap-1",
                p { class: "text-base font-medium text-balance", "{title}" }
                if let Some(description) = description {
                    p { class: "text-sm text-pretty text-muted-foreground", "{description}" }
                }
            }
            {action}
        }
    }
}
