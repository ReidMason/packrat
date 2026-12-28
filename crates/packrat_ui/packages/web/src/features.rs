//! What the host has set up.
use dioxus::prelude::*;

use crate::api_client;

/// Whether the host has a model, or `None` until that is known.
pub fn use_has_model() -> Resource<bool> {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    use_resource(move || async move {
        api_client::fetch_features(&api_base(), auth_token().as_deref())
            .await
            .is_ok_and(|features| features.suggest_details)
    })
}
