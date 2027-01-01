mod support;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use support::TestApp;

const ACCESS_TOKENS: &str = "/api/me/access-tokens";

async fn create(app: &TestApp, credential: Option<&str>, body: Value) -> (StatusCode, Value) {
    app.send(Method::POST, ACCESS_TOKENS, credential, body)
        .await
}

#[tokio::test]
async fn people_create_named_access_tokens() {
    let app = TestApp::new();
    let session = app.sign_in();

    for access in ["view", "view_and_edit"] {
        let request = json!({ "name": "  Laptop ", "access": access });
        let (status, body) = create(&app, Some(&session), request).await;

        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["data"]["name"], "Laptop");
        assert_eq!(body["data"]["access"], access);
        assert!(body["data"]["id"].is_i64());
        assert!(body["data"]["created"].is_string());
        assert!(!body["data"]["secret"].as_str().unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_access_token_needs_a_name() {
    let app = TestApp::new();
    let session = app.sign_in();

    let request = json!({ "name": "  ", "access": "view" });
    let (status, body) = create(&app, Some(&session), request).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["message"], "name must not be empty");
}

#[tokio::test]
async fn deleting_assets_cannot_be_granted() {
    let app = TestApp::new();
    let session = app.sign_in();

    for access in ["assets.delete", "delete"] {
        let request = json!({ "name": "Laptop", "access": access });
        let (status, _) = create(&app, Some(&session), request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[tokio::test]
async fn access_tokens_are_refused_by_the_rest_api() {
    let app = TestApp::new();
    let session = app.sign_in();
    let request = json!({ "name": "Laptop", "access": "view_and_edit" });
    let (_, body) = create(&app, Some(&session), request.clone()).await;
    let secret = body["data"]["secret"].as_str().unwrap();

    for (method, path) in [
        (Method::POST, ACCESS_TOKENS),
        (Method::GET, "/api/me/tenants"),
        (Method::GET, "/api/tenants/1/assets"),
        (Method::POST, "/api/logout"),
    ] {
        for credential in [secret, secret.trim_start_matches("packrat_")] {
            let (status, _) = app
                .send(method.clone(), path, Some(credential), request.clone())
                .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }
}

#[tokio::test]
async fn creating_an_access_token_needs_a_session() {
    let request = json!({ "name": "Laptop", "access": "view" });
    let (status, _) = create(&TestApp::new(), None, request).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
