use dioxus::prelude::*;

/// Opens and closes its children so that what follows slides instead of jumping.
#[component]
pub fn Reveal(show: bool, children: Element) -> Element {
    let rows = if show {
        "grid-rows-[1fr]"
    } else {
        "invisible grid-rows-[0fr] opacity-0"
    };
    rsx! {
        div {
            class: "grid {rows} motion-safe:transition-[grid-template-rows,opacity,visibility] motion-safe:duration-reveal motion-safe:ease-flow",
            aria_hidden: !show,
            div { class: "min-h-0 overflow-hidden", {children} }
        }
    }
}
