use dioxus::prelude::*;
use ui::{
    Alert, Button, ButtonSize, ButtonVariant, Card, CopyField, Dialog, EmptyState, Field,
    SegmentedControl, Shape, Skeleton, Tone, CONTROL,
};

use crate::api_client::{self, AccessTokenDto, CreatedAccessTokenDto, TokenAccess};
use crate::dates::local_date;

const ACCESS_CONTROL: &str = "token-access";

// The scope makes it work in every folder, not only the one it is run in.
fn connect_command(api_base: &str, secret: &str) -> String {
    let url = api_client::mcp_url(api_base);
    format!(
        "claude mcp add --transport http --scope user packrat \"{url}\" --header \"Authorization: Bearer {secret}\""
    )
}

impl TokenAccess {
    const ALL: [Self; 2] = [Self::View, Self::ViewAndEdit];

    fn slug(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::ViewAndEdit => "view_and_edit",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::View => "View only",
            Self::ViewAndEdit => "View and edit",
        }
    }

    fn from_slug(slug: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|access| access.slug() == slug)
            .unwrap_or_default()
    }
}

#[derive(Clone, PartialEq)]
enum Step {
    Listing,
    Creating,
    Created(CreatedAccessTokenDto),
}

#[component]
pub fn AccessTokens() -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut step = use_signal(|| Step::Listing);
    let mut tokens = use_resource(move || async move {
        api_client::list_access_tokens(&api_base(), auth_token().as_deref()).await
    });
    let create_button = |variant| {
        rsx! {
            Button {
                variant,
                onclick: move |_| step.set(Step::Creating),
                "Create access token"
            }
        }
    };

    rsx! {
        Card {
            title: "Access tokens",
            description: "Each one lets an AI assistant use your workspaces.",
            match step() {
                Step::Listing => rsx! {},
                Step::Creating => rsx! {
                    CreateToken {
                        on_created: move |created| {
                            step.set(Step::Created(created));
                            tokens.restart();
                        },
                        on_cancel: move |()| step.set(Step::Listing),
                    }
                },
                Step::Created(created) => rsx! {
                    NewToken { created, on_done: move |()| step.set(Step::Listing) }
                },
            }
            match &*tokens.read() {
                None => rsx! {
                    Skeleton { class: "h-12" }
                },
                Some(Err(e)) => rsx! {
                    Alert { title: "Could not load your access tokens", "{e}" }
                },
                Some(Ok(tokens)) if tokens.is_empty() => rsx! {
                    if step() == Step::Listing {
                        EmptyState {
                            shape: Shape::Box,
                            title: "No access tokens yet",
                            description: "Create one to connect an assistant such as Claude Code.",
                            action: create_button(ButtonVariant::Primary),
                        }
                    }
                },
                Some(Ok(active)) => rsx! {
                    ul {
                        class: "divide-y divide-border",
                        for token in active.iter().cloned() {
                            TokenRow {
                                key: "{token.id}",
                                token,
                                on_revoked: move |id| {
                                    if matches!(&*step.peek(), Step::Created(created) if created.id == id) {
                                        step.set(Step::Listing);
                                    }
                                    tokens.restart();
                                },
                            }
                        }
                    }
                    if step() == Step::Listing {
                        div { {create_button(ButtonVariant::Outline)} }
                    }
                },
            }
        }
    }
}

#[component]
fn CreateToken(
    on_created: EventHandler<CreatedAccessTokenDto>,
    on_cancel: EventHandler<()>,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut name = use_signal(String::new);
    let mut access = use_signal(TokenAccess::default);
    let mut checked = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);
    let name_error = (checked() && name().trim().is_empty()).then(|| "Enter a name.".to_string());

    let create = move |e: FormEvent| {
        e.prevent_default();
        checked.set(true);
        if busy() || name().trim().is_empty() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            let token = auth_token();
            let base = api_base();
            let created =
                api_client::create_access_token(&base, name(), access(), token.as_deref()).await;
            match created {
                Ok(created) => on_created.call(created),
                Err(e) => {
                    error.set(Some(e));
                    busy.set(false);
                }
            }
        });
    };

    rsx! {
        form {
            class: "grid gap-4",
            onsubmit: create,
            Field {
                label: "Name",
                error: name_error.clone(),
                input {
                    class: CONTROL,
                    placeholder: "Claude Code on my laptop",
                    autocomplete: "off",
                    aria_invalid: name_error.is_some(),
                    value: "{name}",
                    oninput: move |e| name.set(e.value()),
                    onmounted: move |e| async move {
                        let _ = e.set_focus(true).await;
                    },
                }
            }
            div {
                class: "grid gap-1.5",
                span { aria_hidden: true, class: "font-medium", "Access" }
                SegmentedControl {
                    name: ACCESS_CONTROL,
                    label: "Access",
                    options: TokenAccess::ALL
                        .map(|access| (access.slug().to_string(), access.label().to_string()))
                        .to_vec(),
                    value: access().slug(),
                    onchange: move |slug: String| access.set(TokenAccess::from_slug(&slug)),
                }
            }
            if let Some(e) = error() {
                Alert { title: "Could not create it", "{e}" }
            }
            div {
                class: "flex flex-wrap gap-2",
                Button { submit: true, loading: busy(), "Create access token" }
                Button {
                    variant: ButtonVariant::Ghost,
                    disabled: busy(),
                    onclick: move |_| on_cancel.call(()),
                    "Cancel"
                }
            }
        }
    }
}

#[component]
fn NewToken(created: CreatedAccessTokenDto, on_done: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();

    rsx! {
        div {
            class: "grid gap-4",
            Alert {
                tone: Tone::Warning,
                title: "Copy “{created.name}” now",
                "This token will not be shown again."
            }
            CopyField {
                label: "Command for Claude Code",
                value: connect_command(&api_base(), &created.secret),
            }
            CopyField { label: "Access token", value: created.secret.clone() }
            div {
                Button { onclick: move |_| on_done.call(()), "Done" }
            }
        }
    }
}

#[component]
fn TokenRow(token: AccessTokenDto, on_revoked: EventHandler<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut asking = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);
    let id = token.id;

    let revoke = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            let session = auth_token();
            match api_client::revoke_access_token(&api_base(), id, session.as_deref()).await {
                Ok(()) => {
                    asking.set(false);
                    on_revoked.call(id);
                }
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };

    rsx! {
        li {
            class: "flex items-center gap-3 py-3",
            div {
                class: "grid min-w-0 flex-1",
                span { class: "font-medium break-words", "{token.name}" }
                span {
                    class: "text-muted-foreground",
                    "{token.access.label()}, created {local_date(&token.created)}"
                }
            }
            Button {
                variant: ButtonVariant::Destructive,
                size: ButtonSize::Small,
                onclick: move |_| {
                    error.set(None);
                    asking.set(true);
                },
                "Revoke"
                span { class: "sr-only", "{token.name}" }
            }
            Dialog {
                open: asking,
                on_close: move |()| asking.set(false),
                title: "Revoke “{token.name}”?",
                actions: rsx! {
                    Button {
                        variant: ButtonVariant::Outline,
                        disabled: busy(),
                        onclick: move |_| asking.set(false),
                        "Cancel"
                    }
                    Button {
                        variant: ButtonVariant::Destructive,
                        loading: busy(),
                        onclick: revoke,
                        "Revoke access token"
                    }
                },
                div {
                    class: "grid gap-3",
                    "The assistant using it loses access straight away. This can't be undone."
                    if let Some(e) = error() {
                        Alert { title: "Could not revoke it", "{e}" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_access_is_read_back_and_matches_the_api() {
        for access in TokenAccess::ALL {
            assert_eq!(TokenAccess::from_slug(access.slug()), access);
            assert_eq!(serde_json::to_value(access).unwrap(), access.slug());
        }
    }

    #[test]
    fn the_command_has_the_server_address_and_the_token() {
        let command = connect_command("http://192.168.1.5:3000/", "packrat_abc");

        assert_eq!(
            command,
            "claude mcp add --transport http --scope user packrat \"http://192.168.1.5:3000/mcp\" --header \"Authorization: Bearer packrat_abc\""
        );
    }
}
