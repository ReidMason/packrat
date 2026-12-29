use dioxus::prelude::*;

use crate::dialog::use_modal;
use crate::{Icon, Shape};

/// One picture as large as the screen allows. `on_close` runs when the person clicks anywhere or
/// presses Escape; the caller then sets `open` to false.
#[component]
pub fn Lightbox(
    open: ReadSignal<bool>,
    on_close: EventHandler<()>,
    label: String,
    children: Element,
) -> Element {
    let id = use_modal(open);
    rsx! {
        dialog {
            id,
            aria_label: "{label}",
            class: "dialog fixed inset-0 m-auto h-fit w-fit max-w-none overflow-hidden rounded-panel bg-popover text-foreground shadow-overlay",
            oncancel: move |_| on_close.call(()),
            onclick: move |_| on_close.call(()),
            {children}
            button {
                r#type: "button",
                aria_label: "Close",
                class: "absolute top-3 right-3 flex size-10 items-center justify-center rounded-full bg-popover shadow-lift hover:bg-well focus-ring",
                Icon { shape: Shape::Close }
            }
        }
    }
}
