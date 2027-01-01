use dioxus::prelude::*;
use ui::{Button, ButtonVariant, Dialog, Spinner, TailwindConfig};
use views::recent_store;
use views::{
    Account, AssetBrowse, AssetDetail, DebugPage, DraftDetail, Home, Inbox, Login, NewAsset,
    TagReviews,
};

mod api_base;
mod api_client;
mod dates;
mod draft_edits;
mod features;
mod inventory;
mod nav;
mod permissions;
mod photo;
mod polling;
mod review;
mod session;
mod theme;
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
    #[route("/tenants/:tenant_id/assets/tags")]
    TagReviews { tenant_id: i64 },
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
            | Self::TagReviews { tenant_id }
            | Self::AssetDetail { tenant_id, .. }
            | Self::Inbox { tenant_id }
            | Self::DraftDetail { tenant_id, .. } => Some(*tenant_id),
            Self::Login {} | Self::Home {} | Self::Account {} | Self::DebugPage {} => None,
        }
    }
}

/// Signs out, first asking about drafts that are not saved yet.
#[derive(Clone, Copy)]
struct SignOut(Callback<()>);

/// How many drafts and group photos the inbox of the active workspace holds.
#[derive(Clone, Copy)]
struct InboxSize(Memo<usize>);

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
    let theme = use_signal(theme::stored);
    let palette = use_signal(theme::stored_palette);
    use_hook(move || theme::apply(*theme.peek(), *palette.peek()));
    use_context_provider(|| theme);
    use_context_provider(|| palette);
    use_context_provider(|| api_base);
    use_context_provider(|| recent);
    use_context_provider(|| auth_token);
    use_context_provider(|| active_tenant);
    let uploads = use_context_provider(uploads::Uploads::new);
    use_context_provider(review::InboxVersion::new);
    let edits = use_context_provider(draft_edits::DraftEdits::new);
    use_hook(move || draft_edits::warn_before_losing(edits));
    let session = use_context_provider(|| session::Session {
        auth_token,
        active_tenant,
        uploads,
    });
    let expired = session::use_expiry(session, edits);
    use_context_provider(|| expired);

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
    let auth_token = use_context::<Signal<Option<String>>>();
    let active_tenant = use_context::<Signal<Option<i64>>>();
    let session = use_context::<session::Session>();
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
    let waiting = use_memo(move || match inbox_size().flatten() {
        Some(Ok(Some(size))) => size,
        _ => 0,
    });
    use_context_provider(|| InboxSize(waiting));

    let mut leaving = use_signal(|| false);
    let mut sign_out = move || {
        leaving.set(false);
        if let Some(token) = auth_token() {
            let base = api_base();
            // Outlives this component, which unmounts once the session ends.
            dioxus::core::spawn_forever(async move {
                edits.settled().await;
                edits.forget(&token);
                if let Err(e) = api_client::logout(&base, &token).await {
                    dioxus::logger::tracing::warn!("could not revoke the session: {e}");
                }
            });
        }
        session.end();
    };
    use_context_provider(|| SignOut(Callback::new(move |()| leaving.set(true))));
    use_effect(move || {
        if leaving() && !edits.any_unsaved() {
            sign_out();
        }
    });

    use_effect(move || {
        if auth_token().is_none() {
            nav.replace(Route::Login {});
        }
    });

    let asking = use_memo(move || leaving() && edits.any_unsaved());

    if auth_token().is_none() {
        return rsx! {
            div {
                class: "flex min-h-dvh items-center justify-center",
                Spinner { label: "Redirecting to sign in", class: "size-6 text-primary" }
            }
        };
    }

    rsx! {
        div {
            class: "md:flex",
            nav::Nav {
                tenant_id: active_tenant(),
                can_edit: can_edit_active(),
                inbox_size: waiting(),
            }
            main {
                class: "min-w-0 flex-1 pb-24 md:pb-0",
                Outlet::<Route> {}
            }
            Dialog {
                open: asking,
                on_close: move |()| leaving.set(false),
                title: "Sign out before your edits are saved?",
                actions: rsx! {
                    Button {
                        variant: ButtonVariant::Outline,
                        onclick: move |_| leaving.set(false),
                        "Stay signed in"
                    }
                    Button {
                        variant: ButtonVariant::Destructive,
                        onclick: move |_| sign_out(),
                        "Sign out anyway"
                    }
                },
                "Some of your edits to drafts are not saved yet. Signing out now may lose them."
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
            ("/tenants/5/assets/tags", Some(5)),
            ("/", None),
            ("/account", None),
        ] {
            assert_eq!(path.parse::<Route>().unwrap().tenant_id(), expected);
        }
    }
}
