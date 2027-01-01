mod support;

use axum::http::{Method, StatusCode};
use packrat_domain::user::UserId;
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
        (Method::GET, ACCESS_TOKENS),
        (Method::DELETE, "/api/me/access-tokens/1"),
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

async fn list(app: &TestApp, credential: &str) -> Value {
    let (status, body) = app
        .send(Method::GET, ACCESS_TOKENS, Some(credential), Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    body["data"].clone()
}

#[tokio::test]
async fn people_see_their_own_tokens_newest_first_without_the_secrets() {
    let app = TestApp::new();
    let ann = app.sign_in_as(UserId::from(1));
    let bob = app.sign_in_as(UserId::from(2));
    assert_eq!(list(&app, &ann).await, json!([]));

    let mut expected = Vec::new();
    for (name, access) in [("Laptop", "view"), ("Desktop", "view_and_edit")] {
        let request = json!({ "name": name, "access": access });
        let (_, body) = create(&app, Some(&ann), request).await;
        expected.insert(
            0,
            json!({
                "id": body["data"]["id"],
                "name": name,
                "access": access,
                "created": body["data"]["created"],
            }),
        );
    }

    assert_eq!(list(&app, &ann).await, json!(expected));
    assert_eq!(list(&app, &bob).await, json!([]));
}

async fn revoke(app: &TestApp, credential: &str, id: &Value) -> (StatusCode, Value) {
    let path = format!("{ACCESS_TOKENS}/{id}");
    app.send(Method::DELETE, &path, Some(credential), Value::Null)
        .await
}

async fn mcp_status(app: &TestApp, token: &Value) -> StatusCode {
    let (status, _) = app.send_mcp(token.as_str(), "tools/list", json!({})).await;
    status
}

#[tokio::test]
async fn a_revoked_token_stops_working_and_nothing_else_does() {
    let app = TestApp::new();
    let session = app.sign_in();
    let request = json!({ "name": "Laptop", "access": "view" });
    let (_, lost) = create(&app, Some(&session), request.clone()).await;
    let (_, kept) = create(&app, Some(&session), request).await;
    let (lost, kept) = (&lost["data"], &kept["data"]);

    let (status, _) = revoke(&app, &session, &lost["id"]).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        mcp_status(&app, &lost["secret"]).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(mcp_status(&app, &kept["secret"]).await, StatusCode::OK);
    let listed = list(&app, &session).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], kept["id"]);
}

#[tokio::test]
async fn someone_elses_token_looks_like_one_that_does_not_exist() {
    let app = TestApp::new();
    let ann = app.sign_in_as(UserId::from(1));
    let bob = app.sign_in_as(UserId::from(2));
    let request = json!({ "name": "Laptop", "access": "view" });
    let (_, anns) = create(&app, Some(&ann), request).await;
    let anns = &anns["data"];

    let missing = revoke(&app, &bob, &json!(999)).await;
    let refused = revoke(&app, &bob, &anns["id"]).await;

    assert_eq!(missing.0, StatusCode::NOT_FOUND);
    assert_eq!(missing.1["error"]["message"], "access token not found");
    assert_eq!(refused, missing);
    assert_eq!(mcp_status(&app, &anns["secret"]).await, StatusCode::OK);

    revoke(&app, &ann, &anns["id"]).await;
    assert_eq!(revoke(&app, &ann, &anns["id"]).await, missing);
}
