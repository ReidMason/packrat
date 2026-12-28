mod support;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use packrat_domain::photo::Photo;
use serde_json::{Value, json};
use support::TestApp;

const FRONT: &[u8] = b"\xFF\xD8\xFF\xE0 the front";
const BACK: &[u8] = b"\xFF\xD8\xFF\xE0 the back";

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

    async fn asset(&self) -> i64 {
        let asset = json!({ "name": "Spanner" });
        let (status, body) = self
            .send(Method::POST, "/api/tenants/1/assets", asset)
            .await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn photo_request(
        &self,
        method: Method,
        tenant_id: i64,
        asset: i64,
        body: impl Into<Body>,
    ) -> (StatusCode, Vec<u8>) {
        let path = format!("/api/tenants/{tenant_id}/assets/{asset}/photo");
        let (status, _, body) = self
            .app
            .send_raw(method, &path, Some(&self.token), "image/jpeg", body.into())
            .await;
        (status, body)
    }

    async fn set(&self, asset: i64, photo: impl Into<Body>) -> StatusCode {
        self.photo_request(Method::PUT, 1, asset, photo).await.0
    }

    async fn remove(&self, asset: i64) -> StatusCode {
        self.photo_request(Method::DELETE, 1, asset, "").await.0
    }

    async fn photo(&self, asset: i64) -> Option<Vec<u8>> {
        let (status, photo) = self.photo_request(Method::GET, 1, asset, "").await;
        (status == StatusCode::OK).then_some(photo)
    }

    async fn has_photo(&self, asset: i64) -> Value {
        let path = format!("/api/tenants/1/assets/{asset}");
        self.send(Method::GET, &path, json!({})).await.1["data"]["has_photo"].clone()
    }
}

#[tokio::test]
async fn an_asset_can_be_given_a_photo_which_can_be_replaced_and_removed() {
    let client = Client::new();
    let asset = client.asset().await;
    assert_eq!(client.has_photo(asset).await, json!(false));

    assert_eq!(client.set(asset, FRONT).await, StatusCode::NO_CONTENT);
    assert_eq!(client.has_photo(asset).await, json!(true));
    assert_eq!(client.photo(asset).await.as_deref(), Some(FRONT));

    assert_eq!(client.set(asset, BACK).await, StatusCode::NO_CONTENT);
    assert_eq!(client.photo(asset).await.as_deref(), Some(BACK));

    for _ in 0..2 {
        assert_eq!(client.remove(asset).await, StatusCode::NO_CONTENT);
        assert_eq!(client.has_photo(asset).await, json!(false));
        assert_eq!(client.photo(asset).await, None);
    }
}

#[tokio::test]
async fn an_added_photo_stays_out_of_the_inbox() {
    let client = Client::new();
    let asset = client.asset().await;
    client.set(asset, FRONT).await;

    let (_, drafts) = client
        .send(Method::GET, "/api/tenants/1/drafts", json!({}))
        .await;
    assert_eq!(drafts["data"], json!([]));
}

#[tokio::test]
async fn a_refused_photo_leaves_the_old_one() {
    let client = Client::new();
    let asset = client.asset().await;
    client.set(asset, FRONT).await;

    let not_a_photo = client.set(asset, "hello").await;
    assert_eq!(not_a_photo, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let too_large = client.set(asset, vec![0; Photo::MAX_BYTES + 1]).await;
    assert_eq!(too_large, StatusCode::PAYLOAD_TOO_LARGE);

    assert_eq!(client.photo(asset).await.as_deref(), Some(FRONT));
}

#[tokio::test]
async fn only_people_who_can_edit_assets_can_change_a_photo() {
    let client = Client::new();
    let asset = client.asset().await;
    client.set(asset, FRONT).await;
    client.app.store.deny(PermissionSlug::AssetsWrite);

    assert_eq!(client.set(asset, BACK).await, StatusCode::FORBIDDEN);
    assert_eq!(client.remove(asset).await, StatusCode::FORBIDDEN);
    assert_eq!(client.photo(asset).await.as_deref(), Some(FRONT));
}

#[tokio::test]
async fn a_photo_needs_an_asset_in_the_same_workspace() {
    let client = Client::new();
    let asset = client.asset().await;
    let deleted = client.asset().await;
    let path = format!("/api/tenants/1/assets/{deleted}");
    client.send(Method::DELETE, &path, json!({})).await;

    for (tenant_id, id) in [(2, asset), (1, deleted), (1, 999)] {
        for method in [Method::PUT, Method::DELETE] {
            let (status, _) = client.photo_request(method, tenant_id, id, FRONT).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
    }
    assert_eq!(client.has_photo(asset).await, json!(false));
}
