use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SliderKind {
    /// Equal columns.
    Row,
    /// Equal columns on small screens, and 40px rows 4px apart on larger ones.
    Nav,
}

/// The solid shape behind the current choice, which stretches to the next one. It stays where it
/// was and fades out when nothing is chosen. The parent must be positioned.
#[component]
pub fn Slider(kind: SliderKind, index: Option<usize>, count: usize) -> Element {
    let mut last = use_hook(|| CopyValue::new(0));
    if let Some(index) = index {
        last.set(index);
    }
    let class = match kind {
        SliderKind::Row => "slider",
        SliderKind::Nav => "slider slider-nav",
    };
    rsx! {
        span {
            aria_hidden: true,
            class,
            style: "--index:{last};--count:{count.max(1)}",
            "data-empty": index.is_none(),
            span {}
            span {}
        }
    }
}
