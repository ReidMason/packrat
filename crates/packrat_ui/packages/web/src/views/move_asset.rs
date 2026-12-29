use dioxus::prelude::*;
use ui::{Alert, Button, ButtonSize, ButtonVariant, Dialog};

use super::location_picker::{LocationChoice, LocationPicker};
use crate::api_client::{self, AssetDto, ExpectedAsset, UpdateAssetRequest};

/// Moves an asset to another container or to the top level. `on_change` asks for the asset to be
/// loaded again.
#[component]
pub fn MoveAsset(asset: ReadSignal<AssetDto>, on_change: EventHandler<()>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();

    let mut open = use_signal(|| false);
    // Stays set after closing, so the contents don't vanish while the dialog fades.
    let mut opened = use_signal(|| false);
    let mut picked = use_signal(|| Option::<Option<i64>>::None);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| Option::<String>::None);
    let mut refresh = use_signal(|| 0u32);

    let tenant_id = use_memo(move || asset.read().tenant_id);
    let asset_id = use_memo(move || asset.read().id);
    let name = use_memo(move || asset.read().name.clone());
    let description = use_memo(move || asset.read().description.clone().unwrap_or_default());
    let tags = use_memo(move || {
        let asset = asset.read();
        asset.tags.iter().map(|tag| tag.name.clone()).collect()
    });
    let current = use_memo(move || asset.read().parent_id);
    let target = use_memo(move || picked().filter(|target| *target != current()));
    let choice = use_memo(move || LocationChoice::Picked(picked().unwrap_or(current())));

    let save = move |_| {
        let Some(target) = target() else { return };
        saving.set(true);
        error.set(None);
        spawn(async move {
            let changes = UpdateAssetRequest {
                parent_id: Some(target),
                expected: ExpectedAsset {
                    parent_id: Some(current()),
                    ..Default::default()
                },
                ..Default::default()
            };
            let result = api_client::update_asset(
                &api_base(),
                tenant_id(),
                asset_id(),
                &changes,
                auth_token().as_deref(),
            )
            .await;
            match result {
                Ok(()) => open.set(false),
                Err(e) => {
                    error.set(Some(e));
                    refresh += 1;
                }
            }
            saving.set(false);
            on_change.call(());
        });
    };

    rsx! {
        Button {
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Small,
            onclick: move |_| {
                picked.set(None);
                error.set(None);
                refresh += 1;
                opened.set(true);
                open.set(true);
            },
            "Move"
        }
        Dialog {
            open,
            on_close: move |()| open.set(false),
            title: "Move “{name}”",
            actions: rsx! {
                Button {
                    variant: ButtonVariant::Outline,
                    disabled: saving(),
                    onclick: move |_| open.set(false),
                    "Cancel"
                }
                Button {
                    loading: saving(),
                    disabled: target().is_none(),
                    onclick: save,
                    "Move"
                }
            },
            if opened() {
                div {
                    class: "grid gap-3 pt-2 text-left",
                    LocationPicker {
                        tenant_id,
                        asset_id: Some(asset_id()),
                        name,
                        description,
                        tags,
                        choice,
                        on_change: move |choice: LocationChoice| picked.set(Some(choice.id())),
                        preselect: false,
                        refresh,
                        disabled: saving,
                    }
                    if let Some(e) = error() {
                        Alert { title: "Could not move it", "{e}" }
                    }
                }
            }
        }
    }
}
