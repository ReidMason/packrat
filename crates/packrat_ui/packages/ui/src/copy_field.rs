use std::sync::atomic::{AtomicUsize, Ordering};

use dioxus::prelude::*;

use crate::{Button, ButtonSize, ButtonVariant, Reveal, CONTROL};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Untried,
    Copied,
    Selected,
}

/// Text to take elsewhere, with a button that copies it, or selects it where the browser refuses.
#[component]
pub fn CopyField(label: String, value: ReadSignal<String>) -> Element {
    let id = use_hook(|| format!("copy-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)));
    let mut outcome = use_signal(|| Outcome::Untried);
    use_effect(move || {
        value.read();
        outcome.set(Outcome::Untried);
    });

    let copy = {
        let id = id.clone();
        move |_| {
            // `navigator.clipboard` is missing over plain HTTP, and `execCommand` only works while the click is handled.
            let copying = document::eval(&format!(
                r#"
                const field = document.getElementById("{id}");
                const select = () => {{
                    field.focus();
                    field.setSelectionRange(0, field.value.length);
                }};
                if (navigator.clipboard) {{
                    try {{
                        await navigator.clipboard.writeText(field.value);
                        return true;
                    }} catch {{}}
                }}
                select();
                try {{
                    return document.execCommand("copy");
                }} catch {{
                    return false;
                }}
                "#
            ));
            spawn(async move {
                let copied = copying.join::<bool>().await.unwrap_or(false);
                outcome.set(if copied {
                    Outcome::Copied
                } else {
                    Outcome::Selected
                });
            });
        }
    };

    rsx! {
        div {
            class: "grid text-sm",
            div {
                class: "flex items-center justify-between gap-3 pb-1.5",
                label { r#for: "{id}", class: "font-medium", "{label}" }
                Button {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Small,
                    onclick: copy,
                    if outcome() == Outcome::Copied { "Copied" } else { "Copy" }
                }
            }
            div {
                role: "status",
                if outcome() == Outcome::Copied {
                    span { class: "sr-only", "Copied" }
                }
                Reveal {
                    show: outcome() == Outcome::Selected,
                    p { class: "pb-1.5 font-medium", "Your browser blocked copying. The text is selected, so copy it yourself." }
                }
            }
            textarea {
                id: "{id}",
                class: "{CONTROL} field-sizing-content resize-none",
                readonly: true,
                rows: 3,
                spellcheck: false,
                value: "{value}",
            }
        }
    }
}
