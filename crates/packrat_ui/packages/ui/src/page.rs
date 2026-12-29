use dioxus::prelude::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum PageWidth {
    Narrow,
    #[default]
    Wide,
}

#[component]
pub fn Page(#[props(default)] width: PageWidth, children: Element) -> Element {
    let width = match width {
        PageWidth::Narrow => "max-w-2xl",
        PageWidth::Wide => "max-w-5xl",
    };
    rsx! {
        div {
            class: "mx-auto grid grid-cols-1 content-start gap-6 px-4 py-6 sm:px-8 sm:py-10 {width} motion-safe:animate-[arrive_var(--transition-duration-reveal)_var(--ease-flow)_both]",
            {children}
        }
    }
}

#[component]
pub fn PageHeader(title: String, description: Option<String>, actions: Option<Element>) -> Element {
    rsx! {
        header {
            class: "flex flex-wrap items-end justify-between gap-x-6 gap-y-3",
            div {
                class: "grid min-w-0 gap-1",
                h1 {
                    class: "text-[1.75rem] leading-9 font-semibold tracking-[-0.035em] text-balance break-words",
                    "{title}"
                }
                if let Some(description) = description {
                    p { class: "max-w-prose text-sm text-muted-foreground", "{description}" }
                }
            }
            if let Some(actions) = actions {
                div { class: "flex flex-wrap items-center gap-2", {actions} }
            }
        }
    }
}
