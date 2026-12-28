use dioxus::prelude::*;

#[component]
pub fn ConfirmDiscard(
    busy: bool,
    on_cancel: EventHandler<()>,
    on_discard: EventHandler<()>,
) -> Element {
    rsx! {
        div {
            class: "flex flex-wrap gap-3",
            button {
                r#type: "button",
                class: "rounded-lg border border-ui-bg-dim px-4 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-dim",
                disabled: busy,
                onclick: move |_| on_cancel.call(()),
                "Cancel"
            }
            button {
                r#type: "button",
                class: "rounded-lg bg-ui-error text-ui-bg px-4 py-2 text-sm font-medium hover:opacity-90 disabled:opacity-50",
                disabled: busy,
                onclick: move |_| on_discard.call(()),
                if busy { "Discarding…" } else { "Discard permanently" }
            }
        }
    }
}
