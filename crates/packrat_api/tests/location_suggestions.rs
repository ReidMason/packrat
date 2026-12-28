mod support;

use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use serde_json::{Value, json};
use support::TestApp;

const ASSETS: &str = "/api/tenants/1/assets";
const SUGGESTIONS: &str = "/api/tenants/1/locations/suggestions";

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

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.app
            .send(Method::POST, path, Some(&self.token), body)
            .await
    }

    async fn create(&self, body: Value) -> Value {
        let (status, body) = self.post(ASSETS, body).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"]["id"].clone()
    }

    async fn suggest(&self, body: Value) -> Value {
        let (status, body) = self.post(SUGGESTIONS, body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["data"].clone()
    }
}

#[tokio::test]
async fn containers_are_suggested_best_first_with_reasons() {
    let client = Client::new();
    let loft = client
        .create(json!({ "name": "Loft", "is_container": true }))
        .await;
    for name in ["Tent", "Roll mat"] {
        client
            .create(json!({ "name": name, "parent_id": loft, "tags": ["Camping"] }))
            .await;
    }
    let crate_ = client
        .create(json!({ "name": "Stove crate", "description": "Gas", "is_container": true }))
        .await;
    client
        .create(json!({ "name": "Drawer", "is_container": true }))
        .await;

    let suggestions = client
        .suggest(
            json!({ "name": "Stove", "description": "Runs on gas", "tags": [" camping ", ""] }),
        )
        .await;

    assert_eq!(
        suggestions,
        json!([
            { "id": loft, "name": "Loft", "reasons": ["Holds 2 things tagged Camping"] },
            {
                "id": crate_,
                "name": "Stove crate",
                "reasons": ["Name matches “stove”", "Description mentions “gas”"]
            },
        ])
    );
}

#[tokio::test]
async fn no_good_match_is_an_empty_list() {
    let client = Client::new();
    client
        .create(json!({ "name": "Loft", "is_container": true }))
        .await;

    assert_eq!(client.suggest(json!({ "name": "Kettle" })).await, json!([]));
    assert_eq!(client.suggest(json!({})).await, json!([]));
}

#[tokio::test]
async fn an_existing_asset_is_not_suggested_itself_or_its_contents() {
    let client = Client::new();
    let toolbox = client
        .create(json!({ "name": "Toolbox", "is_container": true }))
        .await;
    client
        .create(json!({ "name": "Tool tray", "is_container": true, "parent_id": toolbox }))
        .await;
    let shed = client
        .create(json!({ "name": "Tool shed", "is_container": true }))
        .await;
    for name in ["Loft", "Kitchen", "Wardrobe"] {
        client
            .create(json!({ "name": name, "is_container": true }))
            .await;
    }

    let suggestions = client
        .suggest(json!({ "name": "Toolbox", "asset_id": toolbox }))
        .await;

    assert_eq!(
        suggestions,
        json!([{ "id": shed, "name": "Tool shed", "reasons": ["Name matches “toolbox”"] }])
    );
}

#[tokio::test]
async fn only_the_workspaces_own_containers_are_suggested() {
    let client = Client::new();
    let (status, _) = client
        .post(
            "/api/tenants/2/assets",
            json!({ "name": "Camping box", "is_container": true }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    assert_eq!(
        client.suggest(json!({ "name": "Camping stove" })).await,
        json!([])
    );
}

#[tokio::test]
async fn suggestions_need_permission_to_read_assets() {
    let client = Client::new();
    let (status, _) = client
        .app
        .send(Method::POST, SUGGESTIONS, None, json!({}))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    client.app.store.deny(PermissionSlug::AssetsRead);
    let (status, _) = client.post(SUGGESTIONS, json!({ "name": "Tent" })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_database_failure_is_not_exposed() {
    let client = Client::new();
    client.app.store.take_database_down();

    let (status, body) = client.post(SUGGESTIONS, json!({ "name": "Tent" })).await;

    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!body.to_string().contains(support::DATABASE_ERROR));
}
