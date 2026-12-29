use dioxus::prelude::*;

use crate::Reveal;

/// Styling for a text input, textarea or select.
pub const CONTROL: &str = "min-h-10 w-full rounded-control border border-input bg-field px-3 py-2 text-base text-foreground placeholder:text-muted-foreground focus-ring disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-destructive sm:text-sm motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow";

/// Labels the one control passed as `children`.
#[component]
pub fn Field(
    label: String,
    hint: Option<String>,
    #[props(!optional)] error: Option<String>,
    children: Element,
) -> Element {
    // Kept so the message is still there to fold away once the error is fixed.
    let mut last_error = use_hook(|| CopyValue::new(String::new()));
    if let Some(error) = &error {
        last_error.set(error.clone());
    }
    rsx! {
        div {
            class: "grid text-sm",
            label {
                class: "grid gap-1.5",
                span { class: "font-medium", "{label}" }
                {children}
            }
            if let Some(hint) = hint {
                p { class: "pt-1.5 text-muted-foreground", "{hint}" }
            }
            div {
                role: "alert",
                Reveal {
                    show: error.is_some(),
                    p { class: "pt-1.5 font-medium text-destructive", "{last_error}" }
                }
            }
        }
    }
}
