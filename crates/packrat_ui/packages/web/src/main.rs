use dioxus::prelude::*;
use ui::TailwindConfig;
use views::recent_store;
use views::{
    Account, AssetBrowse, AssetDetail, DebugPage, DraftDetail, Home, Inbox, Login, NewAsset,
};

mod api_base;
mod api_client;
mod draft_edits;
mod features;
mod permissions;
mod photo;
mod polling;
mod review;
mod timer;
mod uploads;
mod views;

#[derive(Debug, Clone, Routable, PartialEq)]
#[rustfmt::skip]
enum Route {
    #[route("/login")]
    Login {},
    #[layout(AppShell)]
    #[route("/")]
    Home {},
    #[route("/account")]
    Account {},
    #[route("/tenants/:tenant_id/assets/new")]
    NewAsset { tenant_id: i64 },
    #[route("/tenants/:tenant_id/assets/browse")]
    AssetBrowse { tenant_id: i64 },
    #[route("/tenants/:tenant_id/assets/:id")]
    AssetDetail { tenant_id: i64, id: i64 },
    #[route("/tenants/:tenant_id/inbox")]
    Inbox { tenant_id: i64 },
    #[route("/tenants/:tenant_id/inbox/:id")]
    DraftDetail { tenant_id: i64, id: i64 },
    #[route("/debug")]
    DebugPage {},
}

impl Route {
    fn tenant_id(&self) -> Option<i64> {
        match self {
            Self::NewAsset { tenant_id }
            | Self::AssetBrowse { tenant_id }
            | Self::AssetDetail { tenant_id, .. }
            | Self::Inbox { tenant_id }
            | Self::DraftDetail { tenant_id, .. } => Some(*tenant_id),
            Self::Login {} | Self::Home {} | Self::Account {} | Self::DebugPage {} => None,
        }
    }
}

const FAVICON: Asset = asset!("/assets/favicon.ico");

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let api_base = use_signal(crate::api_base::initial_api_base);
    let recent = use_signal(recent_store::load_recent_disk);
    let auth_token = use_signal(crate::api_base::initial_auth_token);
    let active_tenant = use_signal(crate::api_base::initial_tenant_id);
    use_context_provider(|| api_base);
    use_context_provider(|| recent);
    use_context_provider(|| auth_token);
    use_context_provider(|| active_tenant);
    use_context_provider(uploads::Uploads::new);
    use_context_provider(review::InboxVersion::new);
    let edits = use_context_provider(draft_edits::DraftEdits::new);
    use_hook(move || draft_edits::warn_before_losing(edits));

    rsx! {
        document::Title { "Packrat" }
        document::Link { rel: "icon", href: FAVICON }
        TailwindConfig {
            Router::<Route> {}
        }
    }
}

#[component]
fn AppShell() -> Element {
    let api_base = use_context::<Signal<String>>();
    let mut auth_token = use_context::<Signal<Option<String>>>();
    let mut active_tenant = use_context::<Signal<Option<i64>>>();
    let nav = use_navigator();

    let uploads = use_context::<uploads::Uploads>();
    let edits = use_context::<draft_edits::DraftEdits>();
    let review::InboxVersion(inbox_version) = use_context();
    // Following the route refreshes the count while reviewing one draft after another.
    let route = use_route::<Route>();
    let inbox_size = use_resource(use_reactive!(|route| async move {
        let _ = (route, (uploads.batches_ended)(), inbox_version());
        let token = auth_token()?;
        Some(api_client::inbox_size(&api_base(), active_tenant()?, Some(&token)).await)
    }));
    permissions::use_permissions_provider();
    // The links below lead to the active workspace, which need not be the one on screen.
    let can_edit_active =
        use_memo(move || !matches!(inbox_size().flatten(), None | Some(Ok(None))));
    let inbox_label = match inbox_size().flatten() {
        Some(Ok(Some(size))) if size > 0 => format!("Inbox ({size})"),
        _ => "Inbox".to_string(),
    };

    let mut leaving = use_signal(|| false);
    let mut sign_out = move || {
        leaving.set(false);
        if let Some(token) = auth_token() {
            let base = api_base();
            // Outlives this component, which unmounts on the redirect below.
            dioxus::core::spawn_forever(async move {
                edits.settled().await;
                edits.forget(&token);
                if let Err(e) = api_client::logout(&base, &token).await {
                    dioxus::logger::tracing::warn!("could not revoke the session: {e}");
                }
            });
        }
        crate::api_base::clear_auth_token();
        crate::api_base::clear_tenant_id();
        *auth_token.write() = None;
        *active_tenant.write() = None;
        uploads.forget();
        nav.push(Route::Login {});
    };
    use_effect(move || {
        if leaving() && !edits.any_unsaved() {
            sign_out();
        }
    });

    use_hook(move || {
        if auth_token().is_none() {
            spawn(async move {
                nav.replace(Route::Login {});
            });
        }
    });

    if auth_token().is_none() {
        return rsx! {
            div {
                class: "min-h-screen flex items-center justify-center bg-ui-bg text-ui-text",
                p { class: "text-sm text-ui-text-muted", "Redirecting to sign in…" }
            }
        };
    }

    rsx! {
        div {
            class: "flex min-h-screen",
            aside {
                class: "hidden sm:flex w-52 shrink-0 flex-col border-r border-ui-bg-dim bg-ui-bg-dim/90 py-6 px-4",
                div {
                    class: "text-lg font-semibold text-ui-text tracking-tight",
                    "Packrat"
                }
                p {
                    class: "mt-1 text-xs text-ui-text-muted leading-snug",
                    "Inventory"
                }
                nav {
                    class: "mt-8 flex flex-col gap-1",
                    Link {
                        class: "rounded-lg px-3 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-accent/60",
                        to: Route::Home {},
                        "Dashboard"
                    }
                    {
                        match active_tenant() {
                            Some(tid) => rsx! {
                                Link {
                                    class: "rounded-lg px-3 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-accent/60",
                                    to: Route::AssetBrowse { tenant_id: tid },
                                    "Browse"
                                }
                                if can_edit_active() {
                                    Link {
                                        class: "rounded-lg px-3 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-accent/60",
                                        to: Route::Inbox { tenant_id: tid },
                                        "{inbox_label}"
                                    }
                                    Link {
                                        class: "rounded-lg px-3 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-accent/60",
                                        to: Route::NewAsset { tenant_id: tid },
                                        "New asset"
                                    }
                                }
                            },
                            None => rsx! {
                                p {
                                    class: "rounded-lg px-3 py-2 text-sm text-ui-text-muted",
                                    "New asset — add a workspace in Account"
                                }
                            },
                        }
                    }
                    Link {
                        class: "rounded-lg px-3 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-accent/60",
                        to: Route::Account {},
                        "Account"
                    }
                    Link {
                        class: "rounded-lg px-3 py-2 text-sm font-medium text-ui-text hover:bg-ui-bg-accent/60",
                        to: Route::DebugPage {},
                        "Debug"
                    }
                    button {
                        r#type: "button",
                        class: "mt-4 rounded-lg px-3 py-2 text-sm font-medium text-ui-error hover:bg-ui-error/10 text-left",
                        onclick: move |_| leaving.set(true),
                        "Sign out"
                    }
                }
            }
            div {
                class: "flex-1 flex flex-col min-w-0",
                header {
                    class: "sm:hidden border-b border-ui-bg-dim bg-ui-bg-dim/80 px-4 py-3 flex flex-wrap gap-3",
                    Link {
                        class: "text-sm font-medium text-ui-primary",
                        to: Route::Home {},
                        "Dashboard"
                    }
                    {
                        match active_tenant() {
                            Some(tid) => rsx! {
                                Link {
                                    class: "text-sm font-medium text-ui-text-muted",
                                    to: Route::AssetBrowse { tenant_id: tid },
                                    "Browse"
                                }
                                if can_edit_active() {
                                    Link {
                                        class: "text-sm font-medium text-ui-text-muted",
                                        to: Route::Inbox { tenant_id: tid },
                                        "{inbox_label}"
                                    }
                                    Link {
                                        class: "text-sm font-medium text-ui-text-muted",
                                        to: Route::NewAsset { tenant_id: tid },
                                        "New asset"
                                    }
                                }
                            },
                            None => rsx! {
                                span { class: "text-sm text-ui-text-muted", "New asset" }
                            },
                        }
                    }
                    Link {
                        class: "text-sm font-medium text-ui-text-muted",
                        to: Route::Account {},
                        "Account"
                    }
                    Link {
                        class: "text-sm font-medium text-ui-text-muted",
                        to: Route::DebugPage {},
                        "Debug"
                    }
                    button {
                        r#type: "button",
                        class: "text-sm font-medium text-ui-error",
                        onclick: move |_| leaving.set(true),
                        "Sign out"
                    }
                }
                if leaving() && edits.any_unsaved() {
                    div {
                        role: "alert",
                        class: "flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-ui-error/60 bg-ui-bg-accent px-4 py-3 text-sm",
                        p { class: "text-ui-text",
                            "Some of your edits to drafts are not saved yet. Signing out now may lose them."
                        }
                        button {
                            r#type: "button",
                            class: "font-medium text-ui-primary hover:underline",
                            onclick: move |_| leaving.set(false),
                            "Stay signed in"
                        }
                        button {
                            r#type: "button",
                            class: "font-medium text-ui-error hover:underline",
                            onclick: move |_| sign_out(),
                            "Sign out anyway"
                        }
                    }
                }
                main {
                    class: "flex-1 overflow-y-auto",
                    Outlet::<Route> {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_in_a_workspace_have_one() {
        for (path, expected) in [
            ("/tenants/2/assets/7", Some(2)),
            ("/tenants/3/inbox/7", Some(3)),
            ("/tenants/4/assets/new", Some(4)),
            ("/", None),
            ("/account", None),
        ] {
            assert_eq!(path.parse::<Route>().unwrap().tenant_id(), expected);
        }
    }
}
