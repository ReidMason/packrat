mod support;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use support::TestApp;

const ASSETS: &str = "/api/tenants/1/assets";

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

    async fn create(&self, body: Value) -> i64 {
        let (status, body) = self.send(Method::POST, ASSETS, body).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"]["id"].as_i64().unwrap()
    }

    async fn save(&self, id: i64, body: Value) -> (StatusCode, Value) {
        let path = format!("{ASSETS}/{id}");
        self.send(Method::PATCH, &path, body).await
    }

    async fn details(&self, id: i64) -> Value {
        let path = format!("{ASSETS}/{id}");
        let asset = &self.send(Method::GET, &path, json!({})).await.1["data"];
        json!({
            "name": asset["name"],
            "description": asset["description"],
            "parent_id": asset["parent_id"],
            "tags": names(&asset["tags"]),
        })
    }

    async fn workspace_tags(&self) -> Value {
        let path = "/api/tenants/1/tags/search";
        names(&self.send(Method::POST, path, json!({})).await.1["data"])
    }
}

fn names(tags: &Value) -> Value {
    let tags = tags.as_array().unwrap();
    tags.iter().map(|tag| tag["name"].clone()).collect()
}

#[tokio::test]
async fn accepted_suggestions_are_saved_together_and_keep_existing_tags() {
    let client = Client::new();
    let shed = client
        .create(json!({ "name": "Shed", "is_container": true }))
        .await;
    let id = client
        .create(json!({ "name": "Drill", "tags": ["Tool"] }))
        .await;

    let (status, _) = client
        .save(
            id,
            json!({
                "description": "Cordless",
                "parent_id": shed,
                "add_tags": [" Electric ", "TOOL", "electric"],
            }),
        )
        .await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        client.details(id).await,
        json!({
            "name": "Drill",
            "description": "Cordless",
            "parent_id": shed,
            "tags": ["Electric", "Tool"],
        })
    );
    assert_eq!(client.workspace_tags().await, json!(["Tool", "Electric"]));
}

#[tokio::test]
async fn nothing_is_saved_when_one_suggestion_cannot_be() {
    let client = Client::new();
    let id = client
        .create(json!({ "name": "Toolbox", "is_container": true }))
        .await;
    let tray = client
        .create(json!({ "name": "Tray", "parent_id": id, "is_container": true }))
        .await;
    let before = client.details(id).await;

    for (parent, tag, expected, message) in [
        (
            tray,
            "New",
            StatusCode::CONFLICT,
            "an asset can't be moved under itself or its descendants",
        ),
        (
            999,
            "New",
            StatusCode::BAD_REQUEST,
            "parent asset not found",
        ),
        (
            tray,
            " ",
            StatusCode::BAD_REQUEST,
            "tag name must not be empty",
        ),
    ] {
        let changes = json!({ "description": "Red", "parent_id": parent, "add_tags": [tag] });
        let (status, body) = client.save(id, changes).await;
        assert_eq!(status, expected);
        assert_eq!(body["error"]["message"], message);
    }
    assert_eq!(client.details(id).await, before);
    assert_eq!(client.workspace_tags().await, json!([]));
}

#[tokio::test]
async fn saving_keeps_changes_made_while_suggestions_were_open() {
    let client = Client::new();
    let shed = client
        .create(json!({ "name": "Shed", "is_container": true }))
        .await;
    let id = client.create(json!({ "name": "Drill" })).await;
    let theirs = json!({ "name": "Hammer drill", "parent_id": shed, "add_tags": ["Loud"] });
    client.save(id, theirs).await;

    let mine = json!({
        "description": "Cordless",
        "add_tags": ["Tool"],
        "expected": { "description": null },
    });
    assert_eq!(client.save(id, mine).await.0, StatusCode::NO_CONTENT);

    assert_eq!(
        client.details(id).await,
        json!({
            "name": "Hammer drill",
            "description": "Cordless",
            "parent_id": shed,
            "tags": ["Loud", "Tool"],
        })
    );
}

#[tokio::test]
async fn a_value_someone_else_changed_meanwhile_is_not_overwritten() {
    let client = Client::new();
    let shed = client
        .create(json!({ "name": "Shed", "is_container": true }))
        .await;
    let loft = client
        .create(json!({ "name": "Loft", "is_container": true }))
        .await;
    let id = client.create(json!({ "name": "Drill" })).await;
    client
        .save(id, json!({ "description": "Theirs", "parent_id": shed }))
        .await;
    let before = client.details(id).await;

    for changes in [
        json!({ "description": "Mine", "expected": { "description": null } }),
        json!({ "parent_id": loft, "expected": { "parent_id": null } }),
    ] {
        let mut changes = changes;
        changes["add_tags"] = json!(["Tool"]);
        let (status, body) = client.save(id, changes).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body["error"]["message"],
            "someone changed this asset meanwhile; check its details and save again"
        );
    }
    assert_eq!(client.details(id).await, before);
    assert_eq!(client.workspace_tags().await, json!([]));

    let informed = json!({
        "description": "Mine",
        "parent_id": loft,
        "expected": { "description": "Theirs", "parent_id": shed },
    });
    assert_eq!(client.save(id, informed).await.0, StatusCode::NO_CONTENT);
}
