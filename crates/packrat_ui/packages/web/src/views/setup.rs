use dioxus::prelude::*;
use ui::{
    Alert, Button, ButtonVariant, Field, Icon, List, ListItem, Shape, Tone, CONTROL, ROW_LINK,
};

use crate::api_client::{self, TenantDto};
use crate::session::Expired;
use crate::Route;

const MIN_PASSWORD: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    SignIn,
    Register,
    PickWorkspace,
    CreateWorkspace,
}

/// What the steps share, so going between them keeps the email.
#[derive(Clone, Copy, PartialEq)]
struct Session {
    api_base: Signal<String>,
    auth_token: Signal<Option<String>>,
    active_tenant: Signal<Option<i64>>,
    expired: Signal<Option<Expired>>,
    phase: Signal<Phase>,
    email: Signal<String>,
    workspaces: Signal<Vec<TenantDto>>,
    error: Signal<Option<String>>,
}

impl Session {
    fn go_to(mut self, phase: Phase) {
        self.error.set(None);
        self.phase.set(phase);
    }

    fn start_over(mut self) {
        self.auth_token.set(None);
        crate::api_base::clear_auth_token();
        self.leave_workspace();
        self.workspaces.set(Vec::new());
        self.go_to(Phase::SignIn);
    }

    fn leave_workspace(mut self) {
        crate::api_base::clear_tenant_id();
        self.active_tenant.set(None);
    }

    fn open_workspace(mut self, id: i64) {
        crate::api_base::persist_tenant_id(id);
        self.active_tenant.set(Some(id));
        navigator().push(Route::Home {});
    }

    async fn sign_in(mut self, email: String, password: String) -> Result<(), String> {
        let base = (self.api_base)();
        let token = api_client::login(&base, email, password).await?.token;
        crate::api_base::persist_auth_token(&token);
        self.auth_token.set(Some(token.clone()));
        self.expired.set(None);

        match api_client::list_my_tenants(&base, Some(&token)).await {
            Ok(list) if list.len() == 1 => self.open_workspace(list[0].id),
            Ok(list) => {
                self.leave_workspace();
                self.go_to(if list.is_empty() {
                    Phase::CreateWorkspace
                } else {
                    Phase::PickWorkspace
                });
                self.workspaces.set(list);
            }
            Err(e) => {
                self.leave_workspace();
                self.go_to(Phase::CreateWorkspace);
                self.error
                    .set(Some(format!("Could not load your workspaces. {e}")));
            }
        }
        Ok(())
    }

    async fn register(self, email: String, password: String) -> Result<(), String> {
        let base = (self.api_base)();
        api_client::create_user(&base, email.clone(), password.clone()).await?;
        self.sign_in(email, password)
            .await
            .map_err(|e| format!("Your account was created, but signing in failed. {e}"))
    }
}

/// Signs in or registers, then opens a workspace.
#[component]
pub fn Setup() -> Element {
    let session = Session {
        api_base: use_context(),
        auth_token: use_context(),
        active_tenant: use_context(),
        expired: use_context(),
        phase: use_signal(|| Phase::SignIn),
        email: use_signal(String::new),
        workspaces: use_signal(Vec::new),
        error: use_signal(|| None),
    };

    match (session.phase)() {
        Phase::SignIn => rsx! {
            Credentials { session, registering: false }
        },
        Phase::Register => rsx! {
            Credentials { session, registering: true }
        },
        Phase::PickWorkspace => rsx! { PickWorkspace { session } },
        Phase::CreateWorkspace => rsx! { CreateWorkspace { session } },
    }
}

#[component]
fn Step(title: String, description: Option<String>, children: Element) -> Element {
    rsx! {
        div {
            class: "grid gap-5 rounded-panel bg-card p-6 text-sm shadow-lift sm:p-8 motion-safe:animate-[arrive_var(--transition-duration-reveal)_var(--ease-flow)_both]",
            div {
                class: "grid gap-1",
                h1 { class: "text-2xl font-semibold tracking-[-0.03em]", "{title}" }
                if let Some(description) = description {
                    p { class: "text-muted-foreground", "{description}" }
                }
            }
            {children}
        }
    }
}

fn email_problem(email: &str) -> Option<String> {
    (!email.contains('@')).then(|| "Enter a valid email.".into())
}

fn password_problem(password: &str) -> Option<String> {
    (password.len() < MIN_PASSWORD)
        .then(|| format!("Passwords have at least {MIN_PASSWORD} characters."))
}

#[component]
fn Credentials(session: Session, registering: bool) -> Element {
    let mut email = session.email;
    let mut error = session.error;
    let mut password = use_signal(String::new);
    let mut email_error = use_signal(|| Option::<String>::None);
    let mut password_error = use_signal(|| Option::<String>::None);
    let mut busy = use_signal(|| false);

    let submit = move |e: FormEvent| {
        e.prevent_default();
        if busy() {
            return;
        }
        let (address, secret) = (email().trim().to_string(), password());
        email_error.set(email_problem(&address));
        password_error.set(password_problem(&secret));
        if email_error.peek().is_some() || password_error.peek().is_some() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            let done = if registering {
                session.register(address, secret).await
            } else {
                session.sign_in(address, secret).await
            };
            if let Err(e) = done {
                error.set(Some(e));
            }
            busy.set(false);
        });
    };

    rsx! {
        Step {
            title: if registering { "Create an account" } else { "Sign in" },
            if let Some(expired) = (session.expired)().filter(|_| !registering) {
                Alert {
                    tone: Tone::Warning,
                    title: "Your session has expired",
                    "Sign in again to carry on."
                    if expired.lost_changes {
                        " Your latest photos or edits may not have been saved."
                    }
                }
            }
            form {
                class: "grid gap-4",
                novalidate: true,
                onsubmit: submit,
                Field {
                    label: "Email",
                    error: email_error(),
                    input {
                        class: CONTROL,
                        r#type: "email",
                        autocomplete: "username",
                        aria_invalid: email_error.read().is_some(),
                        value: "{email}",
                        oninput: move |e| {
                            email.set(e.value());
                            email_error.set(None);
                        },
                    }
                }
                Field {
                    label: "Password",
                    error: password_error(),
                    input {
                        class: CONTROL,
                        r#type: "password",
                        autocomplete: if registering { "new-password" } else { "current-password" },
                        placeholder: if registering { "At least {MIN_PASSWORD} characters" },
                        aria_invalid: password_error.read().is_some(),
                        value: "{password}",
                        oninput: move |e| {
                            password.set(e.value());
                            password_error.set(None);
                        },
                    }
                }
                if let Some(e) = error() {
                    Alert { "{e}" }
                }
                Button {
                    submit: true,
                    loading: busy(),
                    if registering { "Create account" } else { "Sign in" }
                }
            }
            div {
                class: "flex flex-wrap items-center justify-center gap-x-1 text-muted-foreground",
                if registering { "Already have an account?" } else { "New to Packrat?" }
                Button {
                    variant: ButtonVariant::Ghost,
                    disabled: busy(),
                    onclick: move |_| {
                        password.set(String::new());
                        email_error.set(None);
                        password_error.set(None);
                        session.go_to(if registering { Phase::SignIn } else { Phase::Register });
                    },
                    span { class: "text-foreground", if registering { "Sign in" } else { "Create an account" } }
                }
            }
        }
    }
}

#[component]
fn OtherAccount(session: Session, #[props(default)] disabled: bool) -> Element {
    rsx! {
        Button {
            variant: ButtonVariant::Ghost,
            disabled,
            onclick: move |_| session.start_over(),
            "Use another account"
        }
    }
}

#[component]
fn PickWorkspace(session: Session) -> Element {
    rsx! {
        Step {
            title: "Choose a workspace",
            List {
                for workspace in (session.workspaces)() {
                    ListItem {
                        key: "{workspace.id}",
                        button {
                            r#type: "button",
                            class: "{ROW_LINK} w-full bg-well text-left",
                            onclick: move |_| session.open_workspace(workspace.id),
                            span { class: "min-w-0 flex-1 truncate font-medium", "{workspace.name}" }
                            Icon { shape: Shape::ChevronRight, class: "size-4 text-muted-foreground" }
                        }
                    }
                }
            }
            OtherAccount { session }
        }
    }
}

#[component]
fn CreateWorkspace(session: Session) -> Element {
    let mut error = session.error;
    let mut name = use_signal(String::new);
    let mut name_error = use_signal(|| Option::<String>::None);
    let mut busy = use_signal(|| false);

    let submit = move |e: FormEvent| {
        e.prevent_default();
        if busy() {
            return;
        }
        let wanted = name().trim().to_string();
        if wanted.is_empty() {
            name_error.set(Some("Give it a name.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            let token = (session.auth_token)();
            let created =
                api_client::create_tenant(&(session.api_base)(), wanted, token.as_deref()).await;
            busy.set(false);
            match created {
                Ok(workspace) => session.open_workspace(workspace.id),
                Err(e) => error.set(Some(e)),
            }
        });
    };

    rsx! {
        Step {
            title: "Create a workspace",
            description: "It holds your assets and the people who share them.",
            form {
                class: "grid gap-4",
                onsubmit: submit,
                Field {
                    label: "Name",
                    error: name_error(),
                    input {
                        class: CONTROL,
                        placeholder: "e.g. Home",
                        aria_invalid: name_error.read().is_some(),
                        value: "{name}",
                        oninput: move |e| {
                            name.set(e.value());
                            name_error.set(None);
                        },
                    }
                }
                if let Some(e) = error() {
                    Alert { "{e}" }
                }
                Button { submit: true, loading: busy(), "Create workspace" }
            }
            OtherAccount { session, disabled: busy() }
        }
    }
}
