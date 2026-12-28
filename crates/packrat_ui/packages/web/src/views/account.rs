use dioxus::prelude::*;
use ui::{
    button_class, Alert, Button, ButtonSize, ButtonVariant, Card, Page, PageHeader, PageWidth,
    SegmentedControl, Skeleton,
};

use crate::theme::{self, Theme};
use crate::{api_client, Route, SignOut};

const THEME_CONTROL: &str = "theme";

#[component]
pub fn Account() -> Element {
    let mut theme = use_context::<Signal<Theme>>();
    let SignOut(sign_out) = use_context();

    rsx! {
        Page {
            width: PageWidth::Narrow,
            PageHeader { title: "Account" }
            CurrentWorkspace {}
            Card {
                title: "Appearance",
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
