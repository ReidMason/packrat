use dioxus::prelude::*;
use ui::{button_class, Alert, ButtonSize, ButtonVariant, Page, PageHeader, SearchField};

use super::asset_row::{AssetList, AssetListSkeleton, AssetRow};
use super::dashboard::{NewAssetLink, NoAssets, SearchResults};
use crate::features::use_has_model;
use crate::inventory::use_inventory;
use crate::permissions::CanEditAssets;
use crate::Route;

#[component]
pub fn AssetBrowse(tenant_id: ReadSignal<i64>) -> Element {
    let mut text = use_signal(String::new);
    let inventory = use_inventory(tenant_id);
    let has_model = use_has_model();
    let CanEditAssets(can_edit) = use_context();

    let count = match &*inventory.read() {
        Some(Ok(inventory)) => match inventory.all().len() {
            0 => None,
            1 => Some("1 asset".to_string()),
            count => Some(format!("{count} assets")),
        },
        _ => None,
    };

    rsx! {
        Page {
            PageHeader {
                title: "Browse",
                description: count.clone(),
                actions: rsx! {
                    if can_edit() && has_model() == Some(true) && count.is_some() {
                        Link {
                            class: button_class(ButtonVariant::Outline, ButtonSize::Medium),
                            to: Route::TagReviews { tenant_id: tenant_id() },
                            "Suggest tags"
                        }
                    }
                    NewAssetLink { tenant_id: tenant_id() }
                },
            }
            SearchField { label: "Search assets", value: text, oninput: move |typed| text.set(typed) }
            match &*inventory.read() {
                None => rsx! { AssetListSkeleton {} },
                Some(Err(e)) => rsx! {
                    Alert { title: "Could not load your assets", "{e}" }
                },
                Some(Ok(inventory)) if inventory.all().is_empty() => rsx! { NoAssets { tenant_id: tenant_id() } },
                Some(Ok(inventory)) if !text.read().trim().is_empty() => rsx! {
                    SearchResults { inventory: inventory.clone(), text: text() }
                },
                Some(Ok(inventory)) => rsx! {
                    AssetList {
                        assets: AssetRow::listed(inventory.all().iter().collect(), inventory),
                    }
                },
            }
        }
    }
}
