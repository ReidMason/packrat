use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderValue, Method, header};
use axum::middleware::from_fn_with_state;
use axum::routing::{delete, get, post, put};
use packrat_domain::photo::Photo;
use std::path::PathBuf;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

use crate::handlers::access_tokens::{
    create_access_token_handler, list_access_tokens_handler, revoke_access_token_handler,
};
use crate::handlers::assets::{
    create_asset_handler, delete_asset_handler, get_asset_handler, get_asset_photo_handler,
    list_assets_handler, list_child_assets_handler, remove_asset_photo_handler,
    search_assets_handler, set_asset_photo_handler, update_asset_handler,
};
use crate::handlers::auth::{login_handler, logout_handler};
use crate::handlers::drafts::{
    add_draft_handler, approve_draft_handler, discard_draft_handler, edit_draft_handler,
    get_draft_handler, get_draft_photo_handler, list_drafts_handler, locate_drafts_handler,
    retry_draft_handler, retry_failed_handler, rotate_draft_photo_handler,
};
use crate::handlers::features::features_handler;
use crate::handlers::group_photos::{
    discard_group_photo_handler, get_group_photo_picture_handler, list_group_photos_handler,
    retry_group_photo_handler,
};
use crate::handlers::health::health_handler;
use crate::handlers::locations::suggest_locations_handler;
use crate::handlers::permissions::list_permissions_handler;
use crate::handlers::ready::ready_handler;
use crate::handlers::suggestions::{suggest_details_handler, suggest_for_asset_handler};
use crate::handlers::tag_reviews::{
    accept_tag_review_handler, dismiss_tag_review_handler, list_tag_reviews_handler,
    start_tag_reviews_handler, stop_tag_reviews_handler,
};
use crate::handlers::tags::{ensure_tag_handler, search_tags_handler, set_asset_tags_handler};
use crate::handlers::tenants::{create_tenant_handler, list_my_tenants_handler};
use crate::handlers::users::create_user_handler;
use crate::mcp;
use crate::middleware::require_session;
use crate::state::AppState;
use crate::static_ui;

const MAX_TYPED_BODY: usize = 64 * 1024;

fn api_router(state: AppState) -> Router {
    let public = Router::new()
        .route("/health", get(health_handler))
        .route("/ready", get(ready_handler))
        .route("/users", post(create_user_handler))
        .route("/login", post(login_handler))
        .with_state(state.clone());

    let protected = Router::new()
        .route("/logout", post(logout_handler))
        .route("/tenants", post(create_tenant_handler))
        .route("/me/tenants", get(list_my_tenants_handler))
        .route(
            "/me/access-tokens",
            get(list_access_tokens_handler).post(create_access_token_handler),
        )
        .route(
            "/me/access-tokens/{id}",
            delete(revoke_access_token_handler),
        )
        .route(
            "/tenants/{tenant_id}/permissions",
            get(list_permissions_handler),
        )
        .route(
            "/tenants/{tenant_id}/tags/search",
            post(search_tags_handler),
        )
        .route("/tenants/{tenant_id}/tags", post(ensure_tag_handler))
        .route(
            "/tenants/{tenant_id}/assets/search",
            post(search_assets_handler),
        )
        .route(
            "/tenants/{tenant_id}/assets/{id}/tags",
            put(set_asset_tags_handler),
        )
        .route(
            "/tenants/{tenant_id}/assets",
            get(list_assets_handler).post(create_asset_handler),
        )
        .route(
            "/tenants/{tenant_id}/assets/{id}/children",
            get(list_child_assets_handler),
        )
        .route(
            "/tenants/{tenant_id}/assets/{id}",
            get(get_asset_handler)
                .patch(update_asset_handler)
                .delete(delete_asset_handler),
        )
        .route(
            "/tenants/{tenant_id}/assets/{id}/photo",
            get(get_asset_photo_handler)
                .put(set_asset_photo_handler)
                .delete(remove_asset_photo_handler)
                .layer(DefaultBodyLimit::max(Photo::MAX_BYTES)),
        )
        .route(
            "/tenants/{tenant_id}/assets/{id}/suggestions",
            post(suggest_for_asset_handler),
        )
        .route(
            "/tenants/{tenant_id}/locations/suggestions",
            post(suggest_locations_handler),
        )
        .route(
            "/tenants/{tenant_id}/drafts",
            get(list_drafts_handler)
                .post(add_draft_handler)
                .layer(DefaultBodyLimit::max(Photo::MAX_BYTES)),
        )
        .route(
            "/tenants/{tenant_id}/drafts/locations",
            get(locate_drafts_handler),
        )
        .route(
            "/tenants/{tenant_id}/drafts/{id}",
            get(get_draft_handler)
                .patch(edit_draft_handler)
                .delete(discard_draft_handler),
        )
        .route(
            "/tenants/{tenant_id}/drafts/{id}/approve",
            post(approve_draft_handler),
        )
        .route(
            "/tenants/{tenant_id}/drafts/{id}/retry",
            post(retry_draft_handler),
        )
        .route(
            "/tenants/{tenant_id}/drafts/retry",
            post(retry_failed_handler),
        )
        .route(
            "/tenants/{tenant_id}/drafts/{id}/photo",
            get(get_draft_photo_handler),
        )
        .route(
            "/tenants/{tenant_id}/drafts/{id}/photo/rotate",
            post(rotate_draft_photo_handler),
        )
        .route(
            "/tenants/{tenant_id}/group-photos",
            get(list_group_photos_handler),
        )
        .route(
            "/tenants/{tenant_id}/group-photos/{id}",
            delete(discard_group_photo_handler),
        )
        .route(
            "/tenants/{tenant_id}/group-photos/{id}/retry",
            post(retry_group_photo_handler),
        )
        .route(
            "/tenants/{tenant_id}/group-photos/{id}/photo",
            get(get_group_photo_picture_handler),
        )
        .route(
            "/tenants/{tenant_id}/tag-reviews",
            get(list_tag_reviews_handler)
                .post(start_tag_reviews_handler)
                .delete(stop_tag_reviews_handler),
        )
        .route(
            "/tenants/{tenant_id}/tag-reviews/{id}",
            delete(dismiss_tag_review_handler),
        )
        .route(
            "/tenants/{tenant_id}/tag-reviews/{id}/accept",
            post(accept_tag_review_handler),
        )
        .route("/features", get(features_handler))
        .route(
            "/tenants/{tenant_id}/suggestions",
            post(suggest_details_handler).layer(DefaultBodyLimit::max(MAX_TYPED_BODY)),
        )
        .layer(from_fn_with_state(state.clone(), require_session))
        .with_state(state.clone());

    Router::new().merge(public).merge(protected)
}

fn cors_layer(origins: Vec<HeaderValue>) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
}

/// Builds the API router. Cross-origin requests are only allowed from `cors_origins`.
pub fn build_app(
    state: AppState,
    static_ui: Option<PathBuf>,
    cors_origins: Vec<HeaderValue>,
) -> Router {
    let api = Router::new()
        .nest("/api", api_router(state.clone()))
        .merge(mcp::router(state));

    let mut router = match static_ui {
        Some(root) => static_ui::apply(api, root),
        None => api,
    };

    if !cors_origins.is_empty() {
        router = router.layer(cors_layer(cors_origins));
    }

    router.layer(TraceLayer::new_for_http())
}
