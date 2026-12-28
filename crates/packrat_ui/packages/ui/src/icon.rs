use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Alert,
    Box,
    ChevronRight,
    Close,
    Home,
    Inbox,
    Person,
    Plus,
    Search,
    Shelves,
}

impl Shape {
    fn path(self) -> &'static str {
        match self {
            Self::Alert => "M12 8v5M12 16.5v.01M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18Z",
            Self::Box => "M4 8.5 12 4l8 4.5v7L12 20l-8-4.5ZM4 8.5l8 4.5 8-4.5M12 13v7M8 6.25l8 4.5",
            Self::ChevronRight => "m9.5 6 6 6-6 6",
            Self::Close => "M7 7l10 10M17 7 7 17",
            Self::Home => "M4 11l8-7 8 7v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2ZM9.5 20v-6h5v6",
            Self::Inbox => "M4 13l2.6-7.2A2 2 0 0 1 8.5 4.5h7a2 2 0 0 1 1.9 1.3L20 13v4.5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2ZM4 13h4.5l1.5 2.5h4l1.5-2.5H20",
            Self::Person => "M12 4a4 4 0 1 0 0 8a4 4 0 0 0 0-8ZM5 20a7 7 0 0 1 14 0",
            Self::Plus => "M12 5v14M5 12h14",
            Self::Search => "M11 4.5a6.5 6.5 0 1 0 0 13a6.5 6.5 0 0 0 0-13ZM15.8 15.8 20 20",
            Self::Shelves => "M5 3.5v17M19 3.5v17M5 11h14M5 19h14M8 11V6.5h4V11M13.5 19v-4.5H17V19",
        }
    }
}

/// Decorative, so pair it with text.
#[component]
pub fn Icon(shape: Shape, #[props(default = "size-5".to_string())] class: String) -> Element {
    rsx! {
        svg {
            class: "shrink-0 {class}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.75",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: shape.path() }
        }
    }
}
