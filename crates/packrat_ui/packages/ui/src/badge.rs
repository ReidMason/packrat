use dioxus::prelude::*;

use crate::Tone;

#[component]
pub fn Badge(#[props(default)] tone: Tone, children: Element) -> Element {
    rsx! {
        span {
            class: "inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full border px-2.5 text-xs font-medium whitespace-nowrap {tone.surface()}",
            {children}
        }
    }
}
