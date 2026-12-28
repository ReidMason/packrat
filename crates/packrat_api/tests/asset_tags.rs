mod support;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use support::TestApp;

const ASSETS: &str = "/api/tenants/1/assets";
const TAGS: &str = "/api/tenants/1/tags";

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

    async fn create(&self, body: Value) -> Value {
        let (status, body) = self.send(Method::POST, ASSETS, body).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"].clone()
    }

    async fn read(&self, id: &Value) -> Value {
        let path = format!("{ASSETS}/{id}");
        let (status, body) = self.send(Method::GET, &path, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].clone()
    }

    async fn add_tag(&self, name: &str) -> Value {
        let (status, body) = self.send(Method::POST, TAGS, json!({ "name": name })).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].clone()
    }

    async fn workspace_tags(&self) -> Value {
        let path = format!("{TAGS}/search");
        let (status, body) = self.send(Method::POST, &path, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].clone()
    }
}

#[tokio::test]
async fn an_asset_can_be_created_with_an_existing_tag() {
    let client = Client::new();
    let tool = client.add_tag("Tool").await;

    let spanner = client
        .create(json!({ "name": "Spanner", "tags": ["Tool"] }))
        .await;

    assert_eq!(spanner["tags"], json!([tool]));
    assert_eq!(client.read(&spanner["id"]).await, spanner);
    assert_eq!(client.workspace_tags().await, json!([tool]));
}

#[tokio::test]
async fn a_new_tag_is_created_with_the_asset() {
    let client = Client::new();
    client.add_tag("Tool").await;

    let camera = client
        .create(json!({ "name": "Camera", "tags": ["  Photography ", "Tool"] }))
        .await;

    let names: Vec<_> = camera["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["name"].clone())
        .collect();
    assert_eq!(names, ["Photography", "Tool"]);
    assert_eq!(client.read(&camera["id"]).await, camera);
    assert_eq!(client.workspace_tags().await.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_new_tag_matching_an_existing_one_uses_it() {
    let client = Client::new();
    let tool = client.add_tag("Tool").await;

    let spanner = client
        .create(json!({ "name": "Spanner", "tags": [" tOOL ", "TOOL"] }))
        .await;

    assert_eq!(spanner["tags"], json!([tool]));
    assert_eq!(client.workspace_tags().await, json!([tool]));
}

#[tokio::test]
async fn a_rejected_asset_leaves_no_new_tags() {
    let client = Client::new();

    for (body, expected) in [
        (
            json!({ "name": " ", "tags": ["Tool"] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "name": "Spanner", "tags": ["Tool", " "] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "name": "Spanner", "tags": ["Tool"], "parent_id": 99 }),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, _) = client.send(Method::POST, ASSETS, body.clone()).await;
        assert_eq!(status, expected, "{body}");
    }

    assert_eq!(client.workspace_tags().await, json!([]));
    let (_, assets) = client.send(Method::GET, ASSETS, json!({})).await;
    assert_eq!(assets["data"], json!([]));
}
