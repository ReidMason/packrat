use dioxus::prelude::*;
use ui::{Alert, Badge, Button, ButtonVariant, Card, Page, PageHeader, Skeleton, Tone};

use super::gallery::Gallery;
use crate::api_client::{self, HealthDto, ReadyDto};

fn spawn_status_refresh(
    base: String,
    mut busy: Signal<bool>,
    mut health: Signal<Option<Result<HealthDto, String>>>,
    mut ready: Signal<Option<Result<ReadyDto, String>>>,
) {
    busy.set(true);
    spawn(async move {
        let (h, r) = api_client::fetch_api_status(&base).await;
        health.set(Some(h));
        ready.set(Some(r));
        busy.set(false);
    });
}

#[component]
pub fn DebugPage() -> Element {
    let api_base = use_context::<Signal<String>>();
    let status_busy = use_signal(|| false);
    let health = use_signal(|| Option::<Result<HealthDto, String>>::None);
    let ready = use_signal(|| Option::<Result<ReadyDto, String>>::None);

    use_hook(move || {
        spawn_status_refresh(api_base(), status_busy, health, ready);
    });

    rsx! {
        Page {
            PageHeader {
                title: "Debug",
                description: "Checks the API this app is using.",
                actions: rsx! {
                    Button {
                        variant: ButtonVariant::Outline,
                        loading: status_busy(),
                        onclick: move |_| {
                            spawn_status_refresh(api_base(), status_busy, health, ready);
                        },
                        "Check again"
                    }
                },
            }
            div {
                class: "grid gap-4 sm:grid-cols-2",
                StatusCard {
                    title: "API",
                    endpoint: "GET /api/health",
                    status: health().map(|result| result.map(|health| health.status)),
                }
                StatusCard {
                    title: "Database",
                    endpoint: "GET /api/ready",
                    status: ready().map(|result| result.map(|ready| ready.database)),
                }
            }
            if cfg!(debug_assertions) {
                Gallery {}
            }
        }
    }
}

#[component]
fn StatusCard(
    title: String,
    endpoint: String,
    #[props(!optional)] status: Option<Result<String, String>>,
) -> Element {
    rsx! {
        Card {
            title,
            description: endpoint,
            match status {
                None => rsx! {
                    Skeleton { class: "h-6 w-20" }
                },
                Some(Ok(status)) => rsx! {
                    div { Badge { tone: Tone::Success, "{status}" } }
                },
                Some(Err(e)) => rsx! {
                    Alert { "{e}" }
                },
            }
        }
    }
}
