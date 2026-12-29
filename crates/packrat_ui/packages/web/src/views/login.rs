use dioxus::prelude::*;
use ui::{Icon, Shape};

use super::setup::Setup;

#[component]
pub fn Login() -> Element {
    rsx! {
        main {
            class: "flex min-h-dvh flex-col items-center justify-center gap-6 px-4 py-10",
            div {
                class: "flex items-center gap-3 text-xl font-semibold tracking-tight",
                span {
                    class: "flex size-11 items-center justify-center rounded-control bg-tint text-tint-foreground",
                    Icon { shape: Shape::Box, class: "size-6" }
                }
                "Packrat"
            }
            div { class: "w-full max-w-sm", Setup {} }
        }
    }
}
