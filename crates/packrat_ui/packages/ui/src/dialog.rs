use std::sync::atomic::{AtomicUsize, Ordering};

use dioxus::prelude::*;

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

/// The id for a `dialog` element that opens and closes with `open`.
pub(crate) fn use_modal(open: ReadSignal<bool>) -> String {
    let id = use_hook(|| format!("dialog-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)));

    use_effect({
        let id = id.clone();
        move || {
            let change = if open() {
                "if (!dialog.open) dialog.showModal()"
            } else {
                "dialog.close()"
            };
            document::eval(&format!(
                "const dialog = document.getElementById('{id}'); if (dialog) {{ {change} }}"
            ));
        }
    });
    id
}

/// A blocking decision. `on_close` runs when the person presses Escape; the caller then sets
/// `open` to false.
#[component]
pub fn Dialog(
    open: ReadSignal<bool>,
    on_close: EventHandler<()>,
    title: String,
    actions: Element,
    children: Element,
) -> Element {
    let id = use_modal(open);
    let title_id = format!("{id}-title");

    rsx! {
        dialog {
            id,
            aria_labelledby: "{title_id}",
            class: "dialog fixed inset-x-0 top-auto bottom-0 m-0 max-h-[calc(100dvh-2rem)] w-full max-w-none overflow-y-auto rounded-t-panel bg-popover text-sm text-foreground shadow-overlay sm:inset-0 sm:m-auto sm:h-fit sm:max-w-md sm:rounded-panel",
            oncancel: move |_| on_close.call(()),
            div {
                class: "grid gap-2 px-6 pt-6 pb-3",
                h2 {
                    id: "{title_id}",
                    class: "text-base font-semibold tracking-[-0.015em]",
                    "{title}"
                }
                div { class: "text-muted-foreground", {children} }
            }
            div {
                class: "sticky bottom-0 flex flex-col-reverse gap-2 bg-popover px-6 pt-2 pb-6 sm:flex-row sm:justify-end",
                {actions}
            }
        }
    }
}
