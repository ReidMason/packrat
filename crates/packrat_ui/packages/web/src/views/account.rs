use dioxus::prelude::*;
use ui::{
    button_class, Alert, Button, ButtonSize, ButtonVariant, Card, Page, PageHeader, PageWidth,
    SegmentedControl, Skeleton,
};

use super::access_tokens::AccessTokens;
use crate::theme::{self, Palette, Theme};
use crate::{api_client, Route, SignOut};

const THEME_CONTROL: &str = "theme";
const PALETTE_CONTROL: &str = "palette";

#[component]
pub fn Account() -> Element {
    let mut theme = use_context::<Signal<Theme>>();
    let palette = use_context::<Signal<Palette>>();
    let SignOut(sign_out) = use_context();

    rsx! {
        Page {
            width: PageWidth::Narrow,
            PageHeader { title: "Account" }
            CurrentWorkspace {}
            Card {
                title: "Appearance",
                if palette().always_dark() {
                    p {
                        class: "flex h-11 items-center justify-center rounded-full bg-well px-4 text-center text-sm text-muted-foreground",
                        "{palette().label()} is always dark"
                    }
                } else {
                    SegmentedControl {
                        name: THEME_CONTROL,
                        label: "Appearance",
                        options: Theme::ALL
                            .map(|theme| (theme.slug().to_string(), theme.label().to_string()))
                            .to_vec(),
                        value: theme().slug(),
                        onchange: move |slug: String| {
                            let chosen = Theme::from_slug(&slug);
                            theme.set(chosen);
                            theme::change(chosen, THEME_CONTROL);
                        },
                    }
                }
                PalettePicker {}
            }
            AccessTokens {}
            div {
                class: "flex flex-wrap items-center justify-between gap-2",
                Button {
                    variant: ButtonVariant::Outline,
                    onclick: move |_| sign_out.call(()),
                    "Sign out"
                }
                Link {
                    class: button_class(ButtonVariant::Ghost, ButtonSize::Medium),
                    to: Route::DebugPage {},
                    "Debug"
                }
            }
        }
    }
}

#[component]
fn PalettePicker() -> Element {
    let mut current = use_context::<Signal<Palette>>();

    rsx! {
        div {
            role: "radiogroup",
            aria_label: "Palette",
            class: "grid grid-cols-2 gap-3 sm:grid-cols-3",
            for palette in Palette::ALL {
                label {
                    key: "{palette.slug()}",
                    class: "group grid cursor-pointer gap-2 text-center text-sm font-medium text-muted-foreground hover:text-foreground has-checked:text-foreground",
                    input {
                        r#type: "radio",
                        class: "sr-only",
                        name: PALETTE_CONTROL,
                        value: palette.slug(),
                        checked: palette == current(),
                        onchange: move |_| {
                            current.set(palette);
                            theme::change_palette(palette, PALETTE_CONTROL);
                        },
                    }
                    PalettePreview { palette }
                    "{palette.label()}"
                }
            }
        }
    }
}

/// A tiny page in the palette's own colours.
#[component]
fn PalettePreview(palette: Palette) -> Element {
    rsx! {
        span {
            aria_hidden: true,
            "data-palette": palette.slug(),
            class: "flex h-20 items-center rounded-well border border-input bg-background p-3 outline-offset-2 outline-primary group-has-checked:outline-2 group-has-focus-visible:outline-4 motion-safe:transition-transform motion-safe:duration-press motion-safe:group-active:scale-[0.97]",
            span {
                class: "flex h-full w-full items-center gap-2 rounded-control bg-card px-2.5",
                span { class: "size-6 shrink-0 rounded-lg bg-tint" }
                span { class: "h-1.5 min-w-0 flex-1 rounded-full bg-muted-foreground/40" }
                span { class: "h-5 w-8 shrink-0 rounded-full bg-primary" }
            }
        }
    }
}

#[component]
fn CurrentWorkspace() -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let active_tenant = use_context::<Signal<Option<i64>>>();
    let workspaces = use_resource(move || async move {
        api_client::list_my_tenants(&api_base(), auth_token().as_deref()).await
    });

    rsx! {
        Card {
            title: "Workspace",
            match (active_tenant(), workspaces()) {
                (None, _) => rsx! {
                    p { class: "text-muted-foreground", "No workspace is selected." }
                },
                (Some(_), None) => rsx! {
                    Skeleton { class: "h-7 w-40" }
                },
                (Some(_), Some(Err(e))) => rsx! {
                    Alert { "{e}" }
                },
                (Some(id), Some(Ok(workspaces))) => {
                    let name = workspaces
                        .into_iter()
                        .find(|workspace| workspace.id == id)
                        .map_or_else(|| format!("Workspace {id}"), |workspace| workspace.name);
                    rsx! {
                        p { class: "text-xl font-semibold tracking-[-0.025em] break-words", "{name}" }
                    }
                }
            }
            div {
                Link {
                    class: button_class(ButtonVariant::Outline, ButtonSize::Medium),
                    to: Route::Login {},
                    "Change or add a workspace"
                }
            }
        }
    }
}
