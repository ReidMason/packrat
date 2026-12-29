use dioxus::prelude::*;

/// Two boxes trading places. Give it a `label` unless the text beside it says what is loading.
#[component]
pub fn Spinner(label: Option<String>, #[props(default)] class: String) -> Element {
    let block = "absolute top-0 left-0 size-[44.4%] rounded-[30%] bg-current motion-safe:animate-[shuffle_var(--transition-duration-shuffle)_var(--ease-flow)_infinite]";
    rsx! {
        span {
            role: if label.is_some() { "status" },
            aria_label: label.clone(),
            aria_hidden: label.is_none(),
            class: "relative inline-block size-4 shrink-0 motion-reduce:animate-[breathe_1s_ease-in-out_infinite_alternate] {class}",
            span { class: "{block}" }
            span { class: "{block} opacity-60 motion-reduce:translate-[125%]", style: "animation-delay:calc(var(--transition-duration-shuffle) / -2)" }
        }
    }
}

#[component]
pub fn Skeleton(#[props(default = "h-4 w-full".to_string())] class: String) -> Element {
    rsx! {
        div {
            aria_hidden: true,
            class: "relative overflow-hidden rounded-control bg-well before:absolute before:inset-0 before:bg-[linear-gradient(90deg,transparent,color-mix(in_oklab,var(--foreground)_7%,transparent),transparent)] before:opacity-0 motion-safe:before:animate-[shimmer_var(--transition-duration-shimmer)_ease-in-out_infinite] motion-safe:before:opacity-100 {class}",
        }
    }
}
