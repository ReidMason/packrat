use dioxus::prelude::*;
use ui::{
    button_class, Alert, Badge, Button, ButtonSize, ButtonVariant, Card, Dialog, Icon, Page,
    PageHeader, Shape, Skeleton, Switch, Tone, CONTROL,
};

use super::asset_name::AssetName;
use super::asset_photo::AssetPhoto;
use super::asset_tree::AssetTree;
use super::improve_asset::ImproveAsset;
use super::move_asset::MoveAsset;
use super::recent_store::{self, RecentBrief};
use super::tag_picker::{find, TagPicker};
use crate::api_client::{self, AssetDto, TagDto, UpdateAssetRequest};
use crate::dates::local_date;
use crate::inventory::{Branch, Inventory};
use crate::permissions::{CanDeleteAssets, CanEditAssets};
use crate::Route;

pub const LINK: &str = "rounded-sm font-medium underline-offset-4 hover:underline focus-ring";

#[component]
pub fn AssetDetail(tenant_id: ReadSignal<i64>, id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();

    let mut loaded = use_resource(move || async move {
        let (base, token) = (api_base(), auth_token());
        let asset = api_client::get_asset(&base, tenant_id(), id(), token.as_deref()).await?;
        let assets = api_client::list_assets(&base, tenant_id(), token.as_deref()).await?;
        Ok::<_, String>((asset, Inventory::from(assets)))
    });

    use_effect(move || {
        if let Some(Ok((asset, _))) = &*loaded.read() {
            if asset.deleted.is_none() {
                recent_store::remember_recent(
                    recent,
                    asset.tenant_id,
                    asset.id,
                    asset.name.clone(),
                );
            }
        }
    });

    let content = match &*loaded.read() {
        None => rsx! {
            Page {
                Skeleton { class: "h-5 w-40" }
                div {
                    class: "grid gap-6 lg:grid-cols-[minmax(0,1fr)_22rem] lg:gap-x-8",
                    Skeleton { class: "aspect-4/3 max-h-[32rem] w-full" }
                    div {
                        class: "grid content-start gap-3",
                        Skeleton { class: "h-9 w-3/4" }
                        Skeleton { class: "h-4 w-1/2" }
                    }
                }
                span { role: "status", class: "sr-only", "Loading asset" }
            }
        },
        Some(Err(e)) => rsx! {
            Page {
                PageHeader { title: "Asset" }
                Alert { title: "Could not load this asset", "{e}" }
                div {
                    Link {
                        class: button_class(ButtonVariant::Outline, ButtonSize::Medium),
                        to: Route::AssetBrowse { tenant_id: tenant_id() },
                        "Browse assets"
                    }
                }
            }
        },
        Some(Ok((asset, inventory))) => rsx! {
            // A list, so that a new key gives each asset its own state.
            for asset in [asset.clone()] {
                AssetPage {
                    key: "{asset.id}",
                    asset,
                    inventory: inventory.clone(),
                    on_change: move |()| loaded.restart(),
                }
            }
        },
    };
    content
}

#[component]
fn AssetPage(asset: AssetDto, inventory: Inventory, on_change: EventHandler<()>) -> Element {
    let CanEditAssets(can_edit) = use_context();
    let CanDeleteAssets(can_delete) = use_context();
    let deleted = asset.deleted.is_some();
    let can_change = can_edit() && !deleted;
    let held = inventory.tree(asset.id);
    let shows_held = asset.is_container || !held.is_empty();
    let shows_photo = asset.has_photo || can_change;
    let has_main = shows_photo || shows_held;
    let columns = if has_main {
        "lg:grid-cols-[minmax(0,1fr)_22rem]"
    } else {
        ""
    };

    rsx! {
        Page {
            Trail {
                tenant_id: asset.tenant_id,
                containers: inventory.trail(&asset).into_iter().cloned().collect::<Vec<_>>(),
                name: asset.name.clone(),
            }
            div {
                class: "grid grid-cols-1 gap-6 lg:grid-rows-[auto_1fr] lg:gap-x-8 {columns}",
                if shows_photo {
                    AssetPhoto {
                        tenant_id: asset.tenant_id,
                        asset_id: asset.id,
                        name: asset.name.clone(),
                        has_photo: asset.has_photo,
                        deleted,
                        on_saved: on_change,
                    }
                }
                div {
                    class: if has_main { "grid content-start gap-6 lg:col-start-2 lg:row-span-2 lg:row-start-1" } else { "grid gap-6" },
                    div {
                        class: "grid gap-3",
                        AssetName { asset: asset.clone(), can_change, on_saved: on_change }
                        if deleted || (asset.is_container && !can_change) {
                            div {
                                class: "flex flex-wrap gap-2",
                                if asset.is_container && !can_change {
                                    Badge { "Container" }
                                }
                                if deleted {
                                    Badge { tone: Tone::Warning, "Deleted" }
                                }
                            }
                        }
                        Description {
                            asset: asset.clone(),
                            can_change,
                            on_saved: on_change,
                            ImproveAsset { asset: asset.clone(), on_change }
                        }
                    }
                    Card {
                        Tags { asset: asset.clone(), can_change, on_saved: on_change }
                        Facts {
                            asset: asset.clone(),
                            location: inventory.location(&asset).cloned(),
                            can_change,
                            on_change,
                        }
                        if can_change {
                            ContainerSwitch {
                                asset: asset.clone(),
                                in_use: !held.is_empty(),
                                on_saved: on_change,
                            }
                        }
                    }
                }
                if shows_held {
                    section {
                        class: "grid content-start gap-3 lg:col-start-1",
                        h2 {
                            class: "text-base font-semibold tracking-[-0.015em]",
                            "Inside"
                            if !held.is_empty() {
                                span { class: "ml-2 font-normal text-muted-foreground", {Branch::count(&held).to_string()} }
                            }
                        }
                        if held.is_empty() {
                            p {
                                class: "rounded-well bg-well px-5 py-6 text-sm text-muted-foreground",
                                "Nothing in here yet"
                            }
                        } else {
                            AssetTree { branches: held }
                        }
                    }
                }
            }
            if can_delete() && !deleted {
                DeleteAsset { asset: asset.clone() }
            }
        }
    }
}

#[component]
fn Trail(tenant_id: i64, containers: Vec<AssetDto>, name: String) -> Element {
    rsx! {
        nav {
            aria_label: "Location",
            ol {
                class: "flex flex-wrap items-center gap-x-1.5 gap-y-1 text-sm text-muted-foreground",
                li {
                    Link { class: LINK, to: Route::AssetBrowse { tenant_id }, "Browse" }
                }
                for container in containers {
                    li {
                        key: "{container.id}",
                        class: "flex min-w-0 items-center gap-1.5",
                        Icon { shape: Shape::ChevronRight, class: "size-3.5" }
                        Link {
                            class: "{LINK} truncate",
                            to: Route::AssetDetail { tenant_id, id: container.id },
                            "{container.name}"
                        }
                    }
                }
                li {
                    class: "flex min-w-0 items-center gap-1.5",
                    Icon { shape: Shape::ChevronRight, class: "size-3.5" }
                    span { class: "truncate text-foreground", aria_current: "page", "{name}" }
                }
            }
        }
    }
}

#[component]
fn Description(
    asset: AssetDto,
    can_change: bool,
    on_saved: EventHandler<()>,
    children: Element,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut draft = use_signal(|| Option::<String>::None);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    let (tenant_id, id) = (asset.tenant_id, asset.id);
    let save = move |e: FormEvent| {
        e.prevent_default();
        let Some(text) = draft() else { return };
        busy.set(true);
        error.set(None);
        spawn(async move {
            let changes = UpdateAssetRequest {
                description: Some(text),
                ..Default::default()
            };
            let token = auth_token();
            match api_client::update_asset(&api_base(), tenant_id, id, &changes, token.as_deref())
                .await
            {
                Ok(()) => {
                    draft.set(None);
                    on_saved.call(());
                }
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };
    let current = asset.description.clone().unwrap_or_default();

    rsx! {
        section {
            aria_label: "Description",
            class: "grid gap-2 text-sm",
            if let Some(text) = draft() {
                form {
                    class: "grid gap-3",
                    onsubmit: save,
                    textarea {
                        class: CONTROL,
                        rows: 4,
                        aria_label: "Description",
                        disabled: busy(),
                        value: "{text}",
                        onmounted: move |e| async move {
                            let _ = e.set_focus(true).await;
                        },
                        oninput: move |e| draft.set(Some(e.value())),
                    }
                    div {
                        class: "flex flex-wrap gap-2",
                        Button { submit: true, size: ButtonSize::Small, loading: busy(), "Save" }
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Small,
                            disabled: busy(),
                            onclick: move |_| {
                                draft.set(None);
                                error.set(None);
                            },
                            "Cancel"
                        }
                    }
                }
            } else {
                if let Some(text) = &asset.description {
                    p { class: "text-base break-words whitespace-pre-wrap text-muted-foreground", "{text}" }
                }
                if can_change {
                    div {
                        class: "-ml-3 flex flex-wrap",
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Small,
                            onclick: move |_| draft.set(Some(current.clone())),
                            if asset.description.is_some() { "Edit description" } else { "Add a description" }
                        }
                        {children}
                    }
                }
            }
            if let Some(e) = error() {
                Alert { title: "Could not save the description", "{e}" }
            }
        }
    }
}

fn names(tags: &[TagDto]) -> Vec<String> {
    tags.iter().map(|tag| tag.name.clone()).collect()
}

#[component]
fn Tags(asset: AssetDto, can_change: bool, on_saved: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let (tenant_id, id) = (asset.tenant_id, asset.id);

    let mut saves = use_signal(|| 0u32);
    let mut wanted = use_signal(|| names(&asset.tags));
    let text = use_signal(String::new);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);

    use_effect(use_reactive(&asset.tags, move |tags| {
        if !*saving.peek() {
            wanted.set(names(&tags));
        }
    }));

    let save = move |mut known: Vec<TagDto>, target: Vec<String>| async move {
        let (base, token) = (api_base(), auth_token());
        let mut ids = Vec::new();
        for name in target {
            let tag = match find(&known, &name) {
                Some(tag) => tag.clone(),
                None => api_client::ensure_tag(&base, tenant_id, name, token.as_deref()).await?,
            };
            ids.push(tag.id);
            known.push(tag);
        }
        api_client::set_asset_tags(&base, tenant_id, id, ids, token.as_deref()).await
    };

    let known = asset.tags.clone();
    let change = move |tags: Vec<String>| {
        wanted.set(tags);
        if saving() {
            return;
        }
        saving.set(true);
        error.set(None);
        let known = known.clone();
        spawn(async move {
            let mut saved = names(&known);
            // Tags changed during a save go out in the next one, so the last change wins.
            while *wanted.peek() != saved {
                let target = wanted.peek().clone();
                if let Err(e) = save(known.clone(), target.clone()).await {
                    error.set(Some(e));
                    wanted.set(saved);
                    break;
                }
                saved = target;
            }
            saving.set(false);
            saves += 1;
            on_saved.call(());
        });
    };

    rsx! {
        section {
            class: "grid gap-2",
            h2 { class: "font-medium", "Tags" }
            if can_change {
                TagPicker { tenant_id, tags: wanted(), text, refresh: saves, on_change: change }
            } else if asset.tags.is_empty() {
                p { class: "text-muted-foreground", "None yet" }
            } else {
                div {
                    class: "flex flex-wrap gap-1.5",
                    for tag in asset.tags.iter() {
                        Badge { key: "{tag.id}", "{tag.name}" }
                    }
                }
            }
            if let Some(e) = error() {
                Alert { title: "Could not save the tags", "{e}" }
            }
        }
    }
}

#[component]
fn Facts(
    asset: AssetDto,
    location: Option<AssetDto>,
    can_change: bool,
    on_change: EventHandler<()>,
) -> Element {
    rsx! {
        dl {
            class: "grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-6 gap-y-2 border-t border-border pt-4",
            dt { class: "text-muted-foreground", "Location" }
            dd {
                class: "flex min-w-0 items-center justify-end gap-1",
                if let Some(location) = location {
                    Link {
                        class: "{LINK} truncate",
                        to: Route::AssetDetail { tenant_id: location.tenant_id, id: location.id },
                        "{location.name}"
                    }
                } else {
                    "None"
                }
                if can_change {
                    div {
                        class: "-mr-3",
                        MoveAsset { asset: asset.clone(), on_change }
                    }
                }
            }
            dt { class: "text-muted-foreground", "Added" }
            dd {
                class: "text-right",
                time { datetime: "{asset.created}", {local_date(&asset.created)} }
            }
        }
    }
}

#[component]
fn ContainerSwitch(asset: AssetDto, in_use: bool, on_saved: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    // Shown at once, before the save and reload confirm it.
    let mut wanted = use_signal(|| asset.is_container);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);
    let (tenant_id, id, saved) = (asset.tenant_id, asset.id, asset.is_container);

    use_effect(use_reactive(&saved, move |saved| wanted.set(saved)));

    let change = move |on: bool| {
        wanted.set(on);
        busy.set(true);
        error.set(None);
        spawn(async move {
            let changes = UpdateAssetRequest {
                is_container: Some(on),
                ..Default::default()
            };
            let token = auth_token();
            match api_client::update_asset(&api_base(), tenant_id, id, &changes, token.as_deref())
                .await
            {
                Ok(()) => on_saved.call(()),
                Err(e) => {
                    wanted.set(!on);
                    error.set(Some(e));
                }
            }
            busy.set(false);
        });
    };

    rsx! {
        div {
            class: "grid gap-2 border-t border-border pt-3",
            Switch {
                label: "Can hold other assets",
                checked: wanted(),
                disabled: busy() || (in_use && wanted()),
                onchange: change,
            }
            if in_use && wanted() {
                p { class: "text-muted-foreground", "Empty it before turning this off." }
            }
            if let Some(e) = error() {
                Alert { title: "Could not change this", "{e}" }
            }
        }
    }
}

#[component]
fn DeleteAsset(asset: AssetDto) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let recent = use_context::<Signal<Vec<RecentBrief>>>();
    let navigator = use_navigator();
    let mut asking = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);
    let (tenant_id, id) = (asset.tenant_id, asset.id);

    let delete = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            let token = auth_token();
            match api_client::delete_asset(&api_base(), tenant_id, id, token.as_deref()).await {
                Ok(()) => {
                    recent_store::remove_recent(recent, id);
                    navigator.replace(Route::AssetBrowse { tenant_id });
                }
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };

    rsx! {
        div {
            Button {
                variant: ButtonVariant::Destructive,
                onclick: move |_| {
                    error.set(None);
                    asking.set(true);
                },
                "Delete asset"
            }
        }
        Dialog {
            open: asking,
            on_close: move |()| asking.set(false),
            title: "Delete “{asset.name}”?",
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
                    onclick: delete,
                    "Delete asset"
                }
            },
            div {
                class: "grid gap-3",
                "This can't be undone."
                if let Some(e) = error() {
                    Alert { title: "Could not delete it", "{e}" }
                }
            }
        }
    }
}
