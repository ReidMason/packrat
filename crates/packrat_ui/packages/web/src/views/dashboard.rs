use dioxus::prelude::*;
use ui::{
    button_class, Alert, Button, ButtonSize, ButtonVariant, EmptyState, Icon, Page, PageHeader,
    SearchField, Shape, ROW_LINK,
};

use super::asset_row::{AssetList, AssetListSkeleton, AssetRow};
use super::recent_store::{save_recent_disk, RecentBrief};
use crate::inventory::{use_inventory, Inventory};
use crate::permissions::CanEditAssets;
use crate::{InboxSize, Route};

const NEWEST_SHOWN: usize = 5;

#[component]
pub fn Dashboard() -> Element {
    let active_tenant = use_context::<Signal<Option<i64>>>();
    rsx! {
        Page {
            if let Some(tenant_id) = active_tenant() {
                Overview { tenant_id }
            } else {
                PageHeader { title: "Dashboard" }
                EmptyState {
                    shape: Shape::Shelves,
                    title: "No workspace yet",
                    description: "A workspace holds your assets and the people who share them.",
                    action: rsx! {
                        Link {
                            class: button_class(ButtonVariant::Primary, ButtonSize::Medium),
                            to: Route::Account {},
                            "Create a workspace"
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn Overview(tenant_id: ReadSignal<i64>) -> Element {
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let mut text = use_signal(String::new);
    let inventory = use_inventory(tenant_id);
    let searching = !text.read().trim().is_empty();

    rsx! {
        PageHeader { title: "Dashboard", actions: rsx! { NewAssetLink { tenant_id: tenant_id() } } }
        SearchField { label: "Search assets", value: text, oninput: move |typed| text.set(typed) }
        if !searching {
            InboxNote { tenant_id: tenant_id() }
        }
        match &*inventory.read() {
            None => rsx! { AssetListSkeleton {} },
            Some(Err(e)) => rsx! {
                Alert { title: "Could not load your assets", "{e}" }
            },
            Some(Ok(inventory)) if inventory.all().is_empty() => rsx! { NoAssets { tenant_id: tenant_id() } },
            Some(Ok(inventory)) if searching => rsx! {
                SearchResults { inventory: inventory.clone(), text: text() }
            },
            Some(Ok(inventory)) => {
                let recent = recent.read();
                let opened: Vec<_> = recent
                    .iter()
                    .filter(|entry| entry.tenant_id == tenant_id())
                    .filter_map(|entry| inventory.get(entry.id))
                    .collect();
                if opened.is_empty() {
                    rsx! {
                        Section {
                            title: "Newest",
                            AssetList { assets: AssetRow::listed(inventory.newest(NEWEST_SHOWN), inventory) }
                        }
                    }
                } else {
                    rsx! {
                        Section {
                            title: "Recent",
                            action: rsx! { ClearRecent {} },
                            AssetList { assets: AssetRow::listed(opened, inventory) }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Section(title: String, action: Option<Element>, children: Element) -> Element {
    rsx! {
        section {
            class: "grid gap-3",
            div {
                class: "flex min-h-8 items-center justify-between gap-3",
                h2 { class: "text-base font-semibold tracking-[-0.015em]", "{title}" }
                {action}
            }
            {children}
        }
    }
}

#[component]
fn ClearRecent() -> Element {
    let mut recent = use_context::<Signal<Vec<RecentBrief>>>();
    rsx! {
        Button {
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Small,
            onclick: move |_| {
                recent.set(Vec::new());
                save_recent_disk(&[]);
            },
            "Clear"
        }
    }
}

#[component]
fn InboxNote(tenant_id: i64) -> Element {
    let InboxSize(size) = use_context();
    if size() == 0 {
        return rsx! {};
    }
    rsx! {
        Link {
            class: "{ROW_LINK} rounded-card bg-card text-sm shadow-lift",
            to: Route::Inbox { tenant_id },
            span {
                class: "flex size-12 shrink-0 items-center justify-center rounded-control bg-tint text-tint-foreground",
                Icon { shape: Shape::Inbox }
            }
            span {
                class: "grid min-w-0 flex-1 gap-0.5",
                span { class: "font-medium", "{size} in your inbox" }
                span { class: "text-muted-foreground", "Review drafts to turn them into assets" }
            }
            Icon { shape: Shape::ChevronRight, class: "size-4 text-muted-foreground" }
        }
    }
}

#[component]
pub fn SearchResults(inventory: Inventory, text: String) -> Element {
    let found = inventory.matching(&text);
    let count = found.len();
    rsx! {
        div {
            role: "status",
            class: if count == 0 { "" } else { "sr-only" },
            if count == 0 {
                EmptyState { shape: Shape::Search, title: "Nothing matches “{text.trim()}”" }
            } else {
                "{count} found"
            }
        }
        if count > 0 {
            AssetList { assets: AssetRow::listed(found, &inventory) }
        }
    }
}

#[component]
pub fn NoAssets(tenant_id: i64) -> Element {
    rsx! {
        EmptyState {
            shape: Shape::Shelves,
            title: "No assets yet",
            description: "Add something you own and say where it lives.",
            action: rsx! { NewAssetLink { tenant_id } },
        }
    }
}

/// Shows nothing to people who can't add assets.
#[component]
pub fn NewAssetLink(tenant_id: i64) -> Element {
    let CanEditAssets(can_edit) = use_context();
    rsx! {
        if can_edit() {
            Link {
                class: button_class(ButtonVariant::Primary, ButtonSize::Medium),
                to: Route::NewAsset { tenant_id },
                Icon { shape: Shape::Plus, class: "size-4" }
                "New asset"
            }
        }
    }
}
