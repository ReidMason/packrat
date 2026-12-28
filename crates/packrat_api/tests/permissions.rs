mod support;

use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use serde_json::{Value, json};
use support::TestApp;

const PERMISSIONS: &str = "/api/tenants/1/permissions";

async fn permissions(app: &TestApp) -> Value {
    let token = app.sign_in();
    let (status, body) = app
        .send(Method::GET, PERMISSIONS, Some(&token), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    body["data"].clone()
}

#[tokio::test]
async fn people_can_ask_what_they_may_do_in_a_workspace() {
    let app = TestApp::new();
    assert_eq!(
        permissions(&app).await,
        json!(["assets.read", "assets.write", "assets.delete"])
    );

    app.store.deny(PermissionSlug::AssetsDelete);
    assert_eq!(
        permissions(&app).await,
        json!(["assets.read", "assets.write"])
    );

    app.store.deny(PermissionSlug::AssetsWrite);
    app.store.deny(PermissionSlug::AssetsRead);
    assert_eq!(permissions(&app).await, json!([]));
}

#[tokio::test]
async fn permissions_are_only_shown_to_someone_signed_in() {
    let (status, _) = TestApp::new()
        .send(Method::GET, PERMISSIONS, None, json!({}))
        .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
