use dioxus::prelude::*;
use ui::{Badge, Icon, List, ListItem, Shape, Skeleton, ROW_LINK};

use super::photo_image::use_photo;
use crate::api_client::{self, AssetDto};
use crate::inventory::Inventory;
use crate::Route;

const TAGS_SHOWN: usize = 2;

/// Assets as rows that open them, each with its photo, location and tags.
#[component]
pub fn AssetList(assets: Vec<AssetRow>) -> Element {
    rsx! {
        List {
            for row in assets {
                ListItem {
                    key: "{row.asset.id}",
                    Row { row }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct AssetRow {
    asset: AssetDto,
    location: Option<String>,
}

impl AssetRow {
    pub fn listed(assets: Vec<&AssetDto>, inventory: &Inventory) -> Vec<Self> {
        let row = |asset: &AssetDto| Self {
            asset: asset.clone(),
            location: inventory.location(asset).map(|found| found.name.clone()),
        };
        assets.into_iter().map(row).collect()
    }

    /// Leaves the location out, for a list of things that all share it.
    pub fn held(assets: Vec<&AssetDto>) -> Vec<Self> {
        let row = |asset: &AssetDto| Self {
            asset: asset.clone(),
            location: None,
        };
        assets.into_iter().map(row).collect()
    }
}

#[component]
fn Row(row: AssetRow) -> Element {
    let AssetRow { asset, location } = row;
    let location = location.map(|name| format!("In {name}"));
    let detail: Vec<String> = location
        .into_iter()
        .chain(asset.description.clone())
        .collect();
    let detail = detail.join(" · ");
    let more_tags = asset.tags.len().saturating_sub(TAGS_SHOWN);

    rsx! {
        Link {
            class: ROW_LINK,
            to: Route::AssetDetail { tenant_id: asset.tenant_id, id: asset.id },
            Thumbnail { asset: asset.clone() }
            span {
                class: "grid min-w-0 flex-1 gap-0.5",
                span { class: "truncate font-medium", "{asset.name}" }
                if !detail.is_empty() {
                    span { class: "truncate text-muted-foreground", "{detail}" }
                }
            }
            if !asset.tags.is_empty() {
                span {
                    class: "hidden shrink-0 items-center gap-1.5 lg:flex",
                    for tag in asset.tags.iter().take(TAGS_SHOWN) {
                        Badge {
                            key: "{tag.id}",
                            span { class: "max-w-32 truncate", "{tag.name}" }
                        }
                    }
                    if more_tags > 0 {
                        span { class: "text-xs text-muted-foreground", "+{more_tags}" }
                    }
                }
            }
            Icon { shape: Shape::ChevronRight, class: "size-4 text-muted-foreground" }
        }
    }
}

#[component]
fn Thumbnail(asset: AssetDto) -> Element {
    // Photos are full size, so only rows that have been on screen load theirs.
    let mut seen = use_signal(|| false);
    let shape = if asset.is_container {
        Shape::Shelves
    } else {
        Shape::Box
    };
    rsx! {
        span {
            class: "relative flex size-12 shrink-0 items-center justify-center overflow-hidden rounded-control bg-tint text-tint-foreground",
            onvisible: move |e| {
                if !seen() && e.data().is_intersecting().unwrap_or(false) {
                    seen.set(true);
                }
            },
            Icon { shape }
            if asset.has_photo && seen() {
                ThumbnailPhoto { tenant_id: asset.tenant_id, id: asset.id }
            }
        }
    }
}

#[component]
fn ThumbnailPhoto(tenant_id: ReadSignal<i64>, id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let url = use_memo(move || api_client::asset_photo_url(&api_base(), tenant_id(), id()));
    let photo = use_photo(url.into(), use_signal(|| 0).into());
    rsx! {
        if let Some(Ok(image)) = photo() {
            img {
                class: "absolute inset-0 size-full object-cover motion-safe:transition-opacity motion-safe:duration-reveal motion-safe:ease-flow motion-safe:starting:opacity-0",
                src: image.as_str(),
                alt: "",
            }
        }
    }
}

/// Stands in for an `AssetList` until it loads.
#[component]
pub fn AssetListSkeleton() -> Element {
    rsx! {
        List {
            for width in ["w-2/5", "w-3/5", "w-1/3", "w-1/2"] {
                ListItem {
                    key: "{width}",
                    div {
                        class: "flex items-center gap-3 px-4 py-3",
                        Skeleton { class: "size-12 shrink-0" }
                        div {
                            class: "grid flex-1 gap-2",
                            Skeleton { class: "h-4 {width}" }
                            Skeleton { class: "h-3 w-1/4" }
                        }
                    }
                }
            }
        }
        span { role: "status", class: "sr-only", "Loading assets" }
    }
}
