//! Every shared component in one place, shown on the debug page of development builds.
use dioxus::prelude::*;
use ui::{
    Alert, Badge, Button, ButtonSize, ButtonVariant, Card, CopyField, Dialog, EmptyState, Field,
    Icon, List, ListItem, SearchField, SegmentedControl, Shape, Skeleton, Spinner, Switch, Tone,
    CONTROL, ROW_LINK,
};

#[component]
pub fn Gallery() -> Element {
    let mut asking = use_signal(|| false);
    let mut size = use_signal(|| "Medium".to_string());
    let mut name = use_signal(String::new);
    let mut search = use_signal(String::new);
    let mut holds = use_signal(|| true);
    let mut checked = use_signal(|| false);
    let error = (checked() && name().trim().is_empty()).then(|| "Enter a name.".to_string());

    rsx! {
        h2 { class: "pt-4 text-xl font-semibold tracking-[-0.025em]", "Components" }
        div {
            class: "grid items-start gap-4 lg:grid-cols-2",
            Card {
                title: "Buttons",
                div {
                    class: "flex flex-wrap items-center gap-2",
                    Button { "Primary" }
                    Button { variant: ButtonVariant::Outline, "Outline" }
                    Button { variant: ButtonVariant::Ghost, "Ghost" }
                    Button { variant: ButtonVariant::Destructive, onclick: move |_| asking.set(true), "Delete…" }
                    Button { loading: true, "Saving" }
                    Button { disabled: true, "Disabled" }
                    Button { size: ButtonSize::Small, "Small" }
                    Button { size: ButtonSize::Large, "Large" }
                }
            }
            Card {
                title: "Field",
                form {
                    class: "grid gap-4",
                    onsubmit: move |e| {
                        e.prevent_default();
                        checked.set(true);
                    },
                    Field {
                        label: "Name",
                        hint: "What you would call it out loud.",
                        error: error.clone(),
                        input {
                            class: CONTROL,
                            placeholder: "Toolbox",
                            aria_invalid: error.is_some(),
                            value: "{name}",
                            oninput: move |e| name.set(e.value()),
                        }
                    }
                    div { Button { submit: true, "Save" } }
                }
                CopyField { label: "Command", value: "docker compose up -d" }
            }
            Card {
                title: "Status",
                div {
                    class: "flex flex-wrap items-center gap-2",
                    Badge { "Neutral" }
                    Badge { tone: Tone::Success, "Ready" }
                    Badge { tone: Tone::Warning, "Waiting" }
                    Badge { tone: Tone::Info, "New" }
                    Badge { tone: Tone::Destructive, "Failed" }
                }
                Alert { title: "Could not save", "The server did not answer." }
                Alert { tone: Tone::Info, "The model is offline. Drafts will wait for it." }
            }
            Card {
                title: "Choice and loading",
                SegmentedControl {
                    name: "gallery-size",
                    label: "Size",
                    options: ["Small", "Medium", "Large"].map(|size| (size.to_string(), size.to_string())).to_vec(),
                    value: size(),
                    onchange: move |chosen| size.set(chosen),
                }
                Switch { label: "Can hold other assets", checked: holds(), onchange: move |on| holds.set(on) }
                SearchField { label: "Search assets", value: search, oninput: move |text| search.set(text) }
                div {
                    class: "flex items-center gap-3 text-muted-foreground",
                    Spinner { class: "text-primary" }
                    "Looking for things in the photo"
                }
                Skeleton { class: "h-5 w-2/5" }
                Skeleton {}
            }
            List {
                for (title, detail) in [("Garage", "12 inside"), ("Toolbox", "In Garage"), ("Spanner", "In Toolbox")] {
                    ListItem {
                        key: "{title}",
                        button {
                            r#type: "button",
                            class: "{ROW_LINK} w-full text-left",
                            span {
                                class: "flex size-11 shrink-0 items-center justify-center rounded-control bg-tint text-tint-foreground",
                                Icon { shape: Shape::Box }
                            }
                            span {
                                class: "grid min-w-0 flex-1",
                                span { class: "truncate font-medium", "{title}" }
                                span { class: "truncate text-muted-foreground", "{detail}" }
                            }
                            Icon { shape: Shape::ChevronRight, class: "size-4 text-muted-foreground" }
                        }
                    }
                }
            }
            EmptyState {
                shape: Shape::Shelves,
                title: "Nothing here yet",
                description: "Add something you own and say where it lives.",
                action: rsx! {
                    Button {
                        Icon { shape: Shape::Plus, class: "size-4" }
                        "New asset"
                    }
                },
            }
        }
        Dialog {
            open: asking,
            on_close: move |()| asking.set(false),
            title: "Delete “Spanner”?",
            actions: rsx! {
                Button { variant: ButtonVariant::Outline, onclick: move |_| asking.set(false), "Cancel" }
                Button { variant: ButtonVariant::Destructive, onclick: move |_| asking.set(false), "Delete" }
            },
            "This can't be undone."
        }
    }
}
