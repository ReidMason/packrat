//! What the signed-in person may do in the workspace on screen, so controls that would only be
//! refused can be hidden. The server still checks every request.
use dioxus::prelude::*;

use crate::{api_client, Route};

/// Whether to show controls that edit assets. False until known.
#[derive(Clone, Copy)]
pub struct CanEditAssets(pub Memo<bool>);

/// Whether to show controls that delete assets. False until known.
#[derive(Clone, Copy)]
pub struct CanDeleteAssets(pub Memo<bool>);

/// Whether the server has said that the person can't edit assets.
#[derive(Clone, Copy)]
pub struct AssetEditingRefused(pub Memo<bool>);

#[derive(Clone, PartialEq)]
struct Loaded {
    tenant_id: i64,
    held: Result<Vec<String>, String>,
}

/// `None` until known. If the server could not say, it is left to refuse the request itself.
fn may(loaded: Option<&Loaded>, tenant_id: Option<i64>, permission: &str) -> Option<bool> {
    let loaded = loaded.filter(|loaded| Some(loaded.tenant_id) == tenant_id)?;
    Some(match &loaded.held {
        Ok(held) => held.iter().any(|slug| slug == permission),
        Err(_) => true,
    })
}

/// Provides the permissions for the workspace in the URL, or for the active one on pages that
/// belong to none.
pub fn use_permissions_provider() {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let active_tenant = use_context::<Signal<Option<i64>>>();
    let route = use_route::<Route>();
    let on_screen = route.tenant_id();

    let tenant_id = use_memo(use_reactive!(|on_screen| on_screen.or(active_tenant())));
    let loaded = use_resource(use_reactive!(|route| async move {
        let _ = route;
        let (tenant_id, token) = (tenant_id()?, auth_token()?);
        let held = api_client::list_permissions(&api_base(), tenant_id, Some(&token)).await;
        Some(Loaded { tenant_id, held })
    }));
    let may = move |permission| may(loaded.read().as_ref()?.as_ref(), tenant_id(), permission);

    let can_edit = use_memo(move || may("assets.write") == Some(true));
    let can_delete = use_memo(move || may("assets.delete") == Some(true));
    let refused = use_memo(move || may("assets.write") == Some(false));
    use_context_provider(|| CanEditAssets(can_edit));
    use_context_provider(|| CanDeleteAssets(can_delete));
    use_context_provider(|| AssetEditingRefused(refused));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_only_count_in_the_workspace_they_were_loaded_for() {
        let viewer_of_1 = Loaded {
            tenant_id: 1,
            held: Ok(vec!["assets.read".into()]),
        };
        let member_of_2 = Loaded {
            tenant_id: 2,
            held: Ok(vec!["assets.read".into(), "assets.write".into()]),
        };

        assert_eq!(may(None, Some(1), "assets.write"), None);
        assert_eq!(
            may(Some(&viewer_of_1), Some(1), "assets.write"),
            Some(false)
        );
        assert_eq!(may(Some(&viewer_of_1), Some(2), "assets.write"), None);
        assert_eq!(may(Some(&member_of_2), Some(2), "assets.write"), Some(true));
        assert_eq!(
            may(Some(&member_of_2), Some(2), "assets.delete"),
            Some(false)
        );
        assert_eq!(may(Some(&member_of_2), None, "assets.write"), None);
    }

    #[test]
    fn controls_stay_when_permissions_could_not_be_loaded() {
        let offline = Loaded {
            tenant_id: 1,
            held: Err("offline".into()),
        };

        assert_eq!(may(Some(&offline), Some(1), "assets.write"), Some(true));
    }
}
