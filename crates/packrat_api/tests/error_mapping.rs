mod support;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use support::TestApp;

const TENANT: &str = "/api/tenants/1";
const OTHER_TENANT: &str = "/api/tenants/2";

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

    async fn send(&self, method: Method, path: String, body: Value) -> (StatusCode, Value) {
        self.app.send(method, &path, Some(&self.token), body).await
    }

    async fn create_asset(&self, tenant: &str, parent_id: Option<i64>) -> (StatusCode, Value) {
        let body = json!({ "name": "Toolbox", "parent_id": parent_id, "is_container": true });
        self.send(Method::POST, format!("{tenant}/assets"), body)
            .await
    }

    async fn asset(&self, tenant: &str, parent_id: Option<i64>) -> i64 {
        let (status, body) = self.create_asset(tenant, parent_id).await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn tag(&self, tenant: &str) -> i64 {
        let body = json!({ "name": "red" });
        let (status, body) = self
            .send(Method::POST, format!("{tenant}/tags"), body)
            .await;
        assert_eq!(status, StatusCode::OK);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn delete_asset(&self, id: i64) -> StatusCode {
        self.send(Method::DELETE, format!("{TENANT}/assets/{id}"), json!({}))
            .await
            .0
    }

    async fn set_tags(&self, asset: i64, tags: &[i64]) -> StatusCode {
        let body = json!({ "tag_ids": tags });
        self.send(Method::PUT, format!("{TENANT}/assets/{asset}/tags"), body)
            .await
            .0
    }
}

#[tokio::test]
async fn creating_under_an_unusable_parent_is_a_bad_request() {
    let client = Client::new();
    let foreign = client.asset(OTHER_TENANT, None).await;

    for parent in [999, foreign] {
        let (status, _) = client.create_asset(TENANT, Some(parent)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn deleting_maps_each_outcome() {
    let client = Client::new();
    let parent = client.asset(TENANT, None).await;
    let child = client.asset(TENANT, Some(parent)).await;

    assert_eq!(client.delete_asset(999).await, StatusCode::NOT_FOUND);
    assert_eq!(client.delete_asset(parent).await, StatusCode::CONFLICT);
    assert_eq!(client.delete_asset(child).await, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn setting_tags_maps_each_outcome() {
    let client = Client::new();
    let asset = client.asset(TENANT, None).await;
    let foreign_asset = client.asset(OTHER_TENANT, None).await;
    let tag = client.tag(TENANT).await;
    let foreign_tag = client.tag(OTHER_TENANT).await;

    assert_eq!(client.set_tags(asset, &[tag]).await, StatusCode::NO_CONTENT);
    assert_eq!(client.set_tags(999, &[tag]).await, StatusCode::NOT_FOUND);
    assert_eq!(
        client.set_tags(asset, &[foreign_tag]).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.set_tags(foreign_asset, &[tag]).await,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn login_does_not_reveal_which_credential_was_wrong() {
    let app = TestApp::new();
    let signup = json!({ "email": "a@example.com", "password": "correct horse" });
    app.post("/api/users", signup).await;

    for (email, password) in [
        ("b@example.com", "correct horse"),
        ("a@example.com", "wrong horse"),
    ] {
        let credentials = json!({ "email": email, "password": password });
        let (status, body) = app.post("/api/login", credentials).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["message"], "Invalid email or password");
    }
}

#[tokio::test]
async fn empty_reads_succeed_and_missing_assets_are_not_found() {
    let client = Client::new();
    let search = json!({ "fuzzyname": "tool" });

    for (method, path, body) in [
        (Method::GET, "assets", json!({})),
        (Method::GET, "assets/1/children", json!({})),
        (Method::POST, "assets/search", search),
        (Method::POST, "tags/search", json!({})),
    ] {
        let (status, body) = client.send(method, format!("{TENANT}/{path}"), body).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body["data"], json!([]), "{path}");
    }

    let (status, _) = client
        .send(Method::GET, format!("{TENANT}/assets/1"), json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn database_failures_return_a_generic_500() {
    let client = Client::new();
    client.app.store.take_database_down();
    let credentials = json!({ "email": "a@example.com", "password": "correct horse" });

    for (method, path, body) in [
        (Method::GET, "/api/tenants/1/assets", json!({})),
        (Method::GET, "/api/tenants/1/assets/1", json!({})),
        (Method::GET, "/api/tenants/1/assets/1/children", json!({})),
        (
            Method::POST,
            "/api/tenants/1/assets/search",
            json!({ "name": "x" }),
        ),
        (
            Method::POST,
            "/api/tenants/1/assets",
            json!({ "name": "x" }),
        ),
        (
            Method::PATCH,
            "/api/tenants/1/assets/1",
            json!({ "name": "x" }),
        ),
        (Method::DELETE, "/api/tenants/1/assets/1", json!({})),
        (Method::PUT, "/api/tenants/1/assets/1/tags", json!({})),
        (Method::POST, "/api/tenants/1/tags", json!({ "name": "x" })),
        (Method::POST, "/api/tenants/1/tags/search", json!({})),
        (Method::GET, "/api/tenants/1/drafts", json!({})),
        (Method::GET, "/api/tenants/1/drafts/1", json!({})),
        (Method::GET, "/api/tenants/1/drafts/1/photo", json!({})),
        (Method::DELETE, "/api/tenants/1/drafts/1", json!({})),
        (Method::POST, "/api/users", credentials.clone()),
        (Method::POST, "/api/login", credentials),
    ] {
        let (status, body) = client.send(method.clone(), path.into(), body).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{method} {path}");
        assert_eq!(
            body["error"]["message"], "internal server error",
            "{method} {path}"
        );
    }
}
