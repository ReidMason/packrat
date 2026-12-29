use dioxus::prelude::*;

use crate::{Icon, Shape, Tone};

#[component]
pub fn Alert(
    #[props(default = Tone::Destructive)] tone: Tone,
    title: Option<String>,
    children: Element,
) -> Element {
    let role = match tone {
        Tone::Destructive | Tone::Warning => "alert",
        _ => "status",
    };
    rsx! {
        div {
            role,
            class: "flex items-start gap-3 rounded-well border p-4 text-sm {tone.surface()} motion-safe:animate-[arrive_var(--transition-duration-reveal)_var(--ease-flow)_both]",
            Icon { shape: Shape::Alert, class: "mt-px size-5" }
            div {
                class: "grid min-w-0 flex-1 gap-1 text-foreground",
                if let Some(title) = title {
                    p { class: "font-medium", "{title}" }
                }
                {children}
            }
        }
    }
}
