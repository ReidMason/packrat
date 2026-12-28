mod support;

use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use serde_json::{Value, json};
use support::TestApp;

struct Client {
    app: TestApp,
    token: String,
}

impl Client {
    fn new() -> Self {
        let app = TestApp::new();
        let token = app.sign_in();
        Self { app, token }
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn asset_in(&self, tenant: i64, name: &str, parent_id: Option<i64>) -> i64 {
        let path = format!("/api/tenants/{tenant}/assets");
        let body = json!({ "name": name, "parent_id": parent_id, "is_container": true });
        let (status, body) = self.send(Method::POST, &path, body).await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn asset(&self, name: &str, parent_id: Option<i64>) -> i64 {
        self.asset_in(1, name, parent_id).await
    }

    async fn update(&self, id: i64, body: Value) -> StatusCode {
        let path = format!("/api/tenants/1/assets/{id}");
        self.send(Method::PATCH, &path, body).await.0
    }

    async fn name_and_parent(&self, id: i64) -> (Value, Value) {
        let path = format!("/api/tenants/1/assets/{id}");
        let (status, body) = self.send(Method::GET, &path, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        (
            body["data"]["name"].clone(),
            body["data"]["parent_id"].clone(),
        )
    }
}

#[tokio::test]
async fn renaming_keeps_the_parent() {
    let client = Client::new();
    let garage = client.asset("Garage", None).await;
    let toolbox = client.asset("Toolbox", Some(garage)).await;

    let status = client
        .update(toolbox, json!({ "name": "Tool chest" }))
        .await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        client.name_and_parent(toolbox).await,
        (json!("Tool chest"), json!(garage))
    );
}

#[tokio::test]
async fn moving_keeps_the_name_and_null_moves_to_the_top_level() {
    let client = Client::new();
    let garage = client.asset("Garage", None).await;
    let toolbox = client.asset("Toolbox", None).await;

    for parent in [json!(garage), json!(null)] {
        let status = client.update(toolbox, json!({ "parent_id": parent })).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(
            client.name_and_parent(toolbox).await,
            (json!("Toolbox"), parent)
        );
    }
}

#[tokio::test]
async fn an_asset_cannot_move_under_itself_or_a_descendant() {
    let client = Client::new();
    let garage = client.asset("Garage", None).await;
    let toolbox = client.asset("Toolbox", Some(garage)).await;
    let spanner = client.asset("Spanner", Some(toolbox)).await;

    for parent in [garage, toolbox, spanner] {
        let status = client.update(garage, json!({ "parent_id": parent })).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }
    assert_eq!(client.name_and_parent(garage).await.1, json!(null));
}

#[tokio::test]
async fn rejects_unusable_parents_blank_names_and_unknown_assets() {
    let client = Client::new();
    let toolbox = client.asset("Toolbox", None).await;
    let foreign = client.asset_in(2, "Foreign", None).await;

    for (id, body, expected) in [
        (
            toolbox,
            json!({ "parent_id": foreign }),
            StatusCode::BAD_REQUEST,
        ),
        (
            toolbox,
            json!({ "parent_id": 999 }),
            StatusCode::BAD_REQUEST,
        ),
        (toolbox, json!({ "name": "  " }), StatusCode::BAD_REQUEST),
        (foreign, json!({ "name": "Mine" }), StatusCode::NOT_FOUND),
        (999, json!({ "name": "Ghost" }), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(client.update(id, body.clone()).await, expected, "{body}");
    }
}

#[tokio::test]
async fn updating_requires_write_permission() {
    let client = Client::new();
    let toolbox = client.asset("Toolbox", None).await;
    client.app.store.deny(PermissionSlug::AssetsWrite);

    let status = client.update(toolbox, json!({ "name": "Mine" })).await;

    assert_eq!(status, StatusCode::FORBIDDEN);
}
