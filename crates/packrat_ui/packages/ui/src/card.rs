use dioxus::prelude::*;

#[component]
pub fn Card(
    title: Option<String>,
    description: Option<String>,
    action: Option<Element>,
    children: Element,
) -> Element {
    rsx! {
        section {
            class: "grid gap-4 rounded-card bg-card p-5 text-sm shadow-lift sm:p-6",
            if title.is_some() || action.is_some() {
                div {
                    class: "flex items-start justify-between gap-3",
                    div {
                        class: "grid min-w-0 gap-0.5",
                        if let Some(title) = title {
                            h2 { class: "text-base font-semibold tracking-[-0.015em]", "{title}" }
                        }
                        if let Some(description) = description {
                            p { class: "text-muted-foreground", "{description}" }
                        }
                    }
                    {action}
                }
            }
            {children}
        }
    }
}
