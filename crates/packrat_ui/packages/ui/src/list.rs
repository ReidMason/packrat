use dioxus::prelude::*;

/// Styling for a link that fills a whole `ListItem`.
pub const ROW_LINK: &str = "flex items-center gap-3 px-4 py-3 focus-ring focus-visible:-outline-offset-2 hover:bg-accent/60 active:bg-accent motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow";

#[component]
pub fn List(children: Element) -> Element {
    rsx! {
        ul {
            class: "divide-y divide-border overflow-hidden rounded-card bg-card text-sm shadow-lift",
            {children}
        }
    }
}

#[component]
pub fn ListItem(children: Element) -> Element {
    rsx! {
        li { {children} }
    }
}
