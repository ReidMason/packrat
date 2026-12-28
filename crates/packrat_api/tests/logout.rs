mod support;

use axum::http::{Method, StatusCode};
use serde_json::json;
use support::TestApp;

async fn list_assets(app: &TestApp, token: &str) -> StatusCode {
    let path = "/api/tenants/1/assets";
    app.send(Method::GET, path, Some(token), json!({})).await.0
}

async fn logout(app: &TestApp, token: Option<&str>) -> StatusCode {
    app.send(Method::POST, "/api/logout", token, json!({}))
        .await
        .0
}

#[tokio::test]
async fn logout_revokes_only_the_current_session() {
    let app = TestApp::new();
    let laptop = app.sign_in();
    let phone = app.sign_in();
    assert_eq!(list_assets(&app, &laptop).await, StatusCode::OK);

    assert_eq!(logout(&app, Some(&laptop)).await, StatusCode::NO_CONTENT);

    assert_eq!(list_assets(&app, &laptop).await, StatusCode::UNAUTHORIZED);
    assert_eq!(list_assets(&app, &phone).await, StatusCode::OK);
}

#[tokio::test]
async fn logout_requires_a_session() {
    let app = TestApp::new();

    assert_eq!(logout(&app, None).await, StatusCode::UNAUTHORIZED);
}
