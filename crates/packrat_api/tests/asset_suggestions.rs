mod support;

use axum::http::{Method, StatusCode};
use packrat_application::{
    DetailSuggestionError, SuggestedDetails, SuggestionSource, TypedDetails,
};
use packrat_domain::PermissionSlug;
use packrat_domain::photo::Photo;
use serde_json::{Value, json};
use support::{FakeModel, TestApp};

const ASSETS: &str = "/api/tenants/1/assets";
const DRAFTS: &str = "/api/tenants/1/drafts";
const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0 a spanner";

struct Client {
    app: TestApp,
    token: String,
}

impl Client {
    async fn new(app: TestApp) -> Self {
        let credentials = json!({ "email": "ada@example.com", "password": "correct horse" });
        app.post("/api/users", credentials.clone()).await;
        let (_, body) = app.post("/api/login", credentials).await;
        let token = body["data"]["token"].as_str().unwrap().to_string();
        Self { app, token }
    }

    async fn suggesting(description: &str, tags: &[&str]) -> Self {
        let reply = SuggestedDetails::new("Another name", description, tags, true);
        Self::new(TestApp::with_model(FakeModel::replying(Ok(reply)))).await
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn create(&self, body: Value) -> i64 {
        let (status, body) = self.send(Method::POST, ASSETS, body).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"]["id"].as_i64().unwrap()
    }

    async fn create_with_photo(&self, details: Value) -> i64 {
        let token = Some(self.token.as_str());
        let (_, _, draft) = self
            .app
            .send_raw(Method::POST, DRAFTS, token, "image/jpeg", JPEG.into())
            .await;
        let draft: Value = serde_json::from_slice(&draft).unwrap();
        let path = format!("{DRAFTS}/{}", draft["data"]["id"]);
        self.send(Method::PATCH, &path, details).await;
        let (status, body) = self
            .send(Method::POST, &format!("{path}/approve"), json!({}))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"]["id"].as_i64().unwrap()
    }

    async fn asset(&self, id: i64) -> Value {
        let path = format!("{ASSETS}/{id}");
        self.send(Method::GET, &path, json!({})).await.1["data"].clone()
    }

    async fn suggest(&self, id: i64) -> (StatusCode, Value) {
        let path = format!("{ASSETS}/{id}/suggestions");
        self.send(Method::POST, &path, json!({})).await
    }
}

#[tokio::test]
async fn an_asset_without_a_photo_gets_suggestions_from_its_text() {
    let reply = SuggestedDetails::new("Toolbox", "Red steel toolbox", &["Storage"], true);
    let model = FakeModel::replying(Ok(reply));
    let client = Client::new(TestApp::with_model(model.clone())).await;
    let id = client
        .create(json!({ "name": "tool box", "description": "red" }))
        .await;
    let before = client.asset(id).await;

    let (status, body) = client.suggest(id).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"],
        json!({ "description": "Red steel toolbox", "tags": ["Storage"] })
    );
    let typed = TypedDetails::parse("tool box", "red").unwrap();
    assert_eq!(model.asked(), [(SuggestionSource::Text(typed), vec![])]);
    assert_eq!(client.asset(id).await, before);
    let (_, tags) = client
        .send(Method::POST, "/api/tenants/1/tags/search", json!({}))
        .await;
    assert_eq!(tags["data"], json!([]));
}

#[tokio::test]
async fn an_asset_with_a_photo_gets_suggestions_from_the_photo() {
    let reply = SuggestedDetails::new("Spanner", "Chrome spanner", &["Tool"], false);
    let model = FakeModel::replying(Ok(reply));
    let client = Client::new(TestApp::with_model(model.clone())).await;
    let id = client.create_with_photo(json!({ "name": "Thing" })).await;

    let (status, body) = client.suggest(id).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"],
        json!({ "description": "Chrome spanner", "tags": ["Tool"] })
    );
    let photo = Photo::parse(JPEG.to_vec()).unwrap();
    assert_eq!(model.asked()[0].0, SuggestionSource::Photo(photo));
}

#[tokio::test]
async fn only_what_would_change_the_asset_is_suggested() {
    let client = Client::suggesting("Red", &[" tOOL ", "storage", "Metal"]).await;
    client
        .create(json!({ "name": "Shelf", "tags": ["Storage"] }))
        .await;
    let id = client
        .create(json!({ "name": "Toolbox", "description": "Red", "tags": ["Tool"] }))
        .await;

    let (_, body) = client.suggest(id).await;

    assert_eq!(
        body["data"],
        json!({ "description": null, "tags": ["Storage", "Metal"] })
    );
}

#[tokio::test]
async fn without_a_model_only_locations_are_suggested() {
    let client = Client::new(TestApp::new()).await;
    let toolbox = client
        .create(json!({ "name": "Toolbox", "is_container": true }))
        .await;
    client
        .create(json!({ "name": "Toolbox tray", "is_container": true, "parent_id": toolbox }))
        .await;
    let shelf = client
        .create(json!({ "name": "Toolbox shelf", "is_container": true }))
        .await;
    for name in ["Loft", "Kitchen", "Wardrobe"] {
        client
            .create(json!({ "name": name, "is_container": true }))
            .await;
    }

    let (status, body) = client.suggest(toolbox).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body["error"]["message"],
        "this server has no model set up for suggestions"
    );

    let (status, body) = client
        .send(
            Method::POST,
            "/api/tenants/1/locations/suggestions",
            json!({ "asset_id": toolbox, "name": "Toolbox" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let suggested = body["data"].as_array().unwrap();
    let ids: Vec<_> = suggested.iter().map(|s| s["id"].clone()).collect();
    assert_eq!(ids, [json!(shelf)]);
}

#[tokio::test]
async fn unknown_removed_and_foreign_assets_get_no_suggestions() {
    let model = FakeModel::never_replying();
    let client = Client::new(TestApp::with_model(model.clone())).await;
    let removed = client.create(json!({ "name": "Kettle" })).await;
    client
        .send(Method::DELETE, &format!("{ASSETS}/{removed}"), json!({}))
        .await;
    let (_, foreign) = client
        .send(
            Method::POST,
            "/api/tenants/2/assets",
            json!({ "name": "Lamp" }),
        )
        .await;

    for id in [999, removed, foreign["data"]["id"].as_i64().unwrap()] {
        let (status, body) = client.suggest(id).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["message"], "asset not found");
    }
    assert!(model.asked().is_empty());
}

#[tokio::test]
async fn suggesting_for_an_asset_requires_permission_to_edit_it() {
    let model = FakeModel::never_replying();
    let client = Client::new(TestApp::with_model(model.clone())).await;
    let id = client.create(json!({ "name": "Kettle" })).await;
    client.app.store.deny(PermissionSlug::AssetsWrite);

    assert_eq!(client.suggest(id).await.0, StatusCode::FORBIDDEN);
    assert!(model.asked().is_empty());
}

#[tokio::test]
async fn failures_are_explained_without_the_cause() {
    let failure = DetailSuggestionError::Unavailable("10.0.0.5 refused".into());
    let client = Client::new(TestApp::with_model(FakeModel::replying(Err(failure)))).await;
    let id = client.create(json!({ "name": "Kettle" })).await;

    let (status, body) = client.suggest(id).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        body["error"]["message"],
        "the model could not be used; try again or carry on without it"
    );

    client.app.store.take_database_down();
    let (status, body) = client.suggest(id).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!body.to_string().contains(support::DATABASE_ERROR));
}
