use dioxus::prelude::*;
use ui::{Alert, Button, ButtonVariant, Dialog};

/// Asks before permanently deleting something from the inbox.
#[component]
pub fn DiscardDialog(
    open: Signal<bool>,
    title: String,
    description: String,
    busy: bool,
    #[props(!optional)] error: Option<String>,
    on_discard: EventHandler<()>,
) -> Element {
    rsx! {
        Dialog {
            open,
            on_close: move |()| open.set(false),
            title,
            actions: rsx! {
                Button {
                    variant: ButtonVariant::Outline,
                    disabled: busy,
                    onclick: move |_| open.set(false),
                    "Cancel"
                }
                Button {
                    variant: ButtonVariant::Destructive,
                    loading: busy,
                    onclick: move |_| on_discard.call(()),
                    "Discard"
                }
            },
            div {
                class: "grid gap-3",
                "{description}"
                if let Some(e) = error {
                    Alert { title: "Could not discard it", "{e}" }
                }
            }
        }
    }
}
