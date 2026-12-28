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

    async fn create(&self, body: Value) -> Value {
        let (status, body) = self.send(Method::POST, ASSETS, body).await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"].clone()
    }

    async fn update(&self, id: &Value, body: Value) -> (StatusCode, Value) {
        self.send(Method::PATCH, &format!("{ASSETS}/{id}"), body)
            .await
    }

    async fn read(&self, id: &Value) -> Value {
        let path = format!("{ASSETS}/{id}");
        let (status, body) = self.send(Method::GET, &path, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].clone()
    }
}

#[tokio::test]
async fn an_asset_is_a_container_only_when_marked() {
    let client = Client::new();

    for (body, expected) in [
        (json!({ "name": "Spanner" }), false),
        (json!({ "name": "Spanner", "is_container": false }), false),
        (json!({ "name": "Toolbox", "is_container": true }), true),
    ] {
        let asset = client.create(body.clone()).await;
        assert_eq!(asset["is_container"], json!(expected), "{body}");
        assert_eq!(client.read(&asset["id"]).await, asset);
    }
}

#[tokio::test]
async fn the_container_setting_can_be_changed_alone() {
    let client = Client::new();
    let toolbox = client
        .create(json!({ "name": "Toolbox", "description": "Red" }))
        .await;

    for (body, expected) in [
        (json!({ "is_container": true }), true),
        (json!({ "description": "Red" }), true),
        (json!({ "is_container": false }), false),
    ] {
        let (status, _) = client.update(&toolbox["id"], body).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let mut after = toolbox.clone();
        after["is_container"] = json!(expected);
        assert_eq!(client.read(&toolbox["id"]).await, after);
    }
}

#[tokio::test]
async fn only_containers_can_hold_assets() {
    let client = Client::new();
    let spanner = client.create(json!({ "name": "Spanner" })).await;
    let drill = client.create(json!({ "name": "Drill" })).await;
    let in_spanner = json!({ "name": "Bolt", "parent_id": spanner["id"] });

    let create = client.send(Method::POST, ASSETS, in_spanner.clone()).await;
    let move_drill = json!({ "parent_id": spanner["id"] });
    let moved = client.update(&drill["id"], move_drill.clone()).await;

    for (status, body) in [create, moved] {
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body["error"]["message"],
            "only a container can hold other assets"
        );
    }
    assert_eq!(client.read(&drill["id"]).await["parent_id"], json!(null));

    let mark = json!({ "is_container": true });
    client.update(&spanner["id"], mark).await;
    client.create(in_spanner).await;
    let (status, _) = client.update(&drill["id"], move_drill).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_container_can_sit_inside_another() {
    let client = Client::new();
    let garage = client
        .create(json!({ "name": "Garage", "is_container": true }))
        .await;
    let toolbox = client
        .create(json!({ "name": "Toolbox", "is_container": true, "parent_id": garage["id"] }))
        .await;

    let spanner = client
        .create(json!({ "name": "Spanner", "parent_id": toolbox["id"] }))
        .await;

    assert_eq!(spanner["parent_id"], toolbox["id"]);
}

#[tokio::test]
async fn a_container_can_be_unmarked_only_once_it_is_empty() {
    let client = Client::new();
    let toolbox = client
        .create(json!({ "name": "Toolbox", "is_container": true }))
        .await["id"]
        .clone();
    let in_toolbox = |name| json!({ "name": name, "parent_id": toolbox });
    let moved_out = client.create(in_toolbox("Spanner")).await["id"].clone();
    let deleted = client.create(in_toolbox("Drill")).await["id"].clone();
    let unmark = json!({ "name": "Box", "is_container": false });

    let top_level = json!({ "parent_id": null });
    let steps = [(Method::PATCH, moved_out), (Method::DELETE, deleted)];
    for (method, id) in steps {
        let (status, body) = client.update(&toolbox, unmark.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body["error"]["message"],
            "a container that still holds assets can't be unmarked"
        );
        assert_eq!(client.read(&toolbox).await["name"], "Toolbox");

        let path = format!("{ASSETS}/{id}");
        let (status, _) = client.send(method, &path, top_level.clone()).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    let (status, _) = client.update(&toolbox, unmark).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(client.read(&toolbox).await["is_container"], json!(false));
}
