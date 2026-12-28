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

    async fn read(&self, path: &str) -> Value {
        let (status, body) = self.send(Method::GET, path, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].clone()
    }
}

#[tokio::test]
async fn a_description_is_returned_wherever_the_asset_is() {
    let client = Client::new();
    let garage = client
        .create(json!({ "name": "Garage", "is_container": true }))
        .await["id"]
        .clone();
    let drill = client
        .create(json!({
            "name": "Drill",
            "description": "  Cordless, 18V\nTwo batteries ",
            "parent_id": garage,
        }))
        .await;

    let expected = json!("Cordless, 18V\nTwo batteries");
    assert_eq!(drill["description"], expected);
    let id = &drill["id"];
    let by_id = client.read(&format!("{ASSETS}/{id}")).await;
    assert_eq!(by_id["description"], expected);
    let children = client.read(&format!("{ASSETS}/{garage}/children")).await;
    assert_eq!(children[0]["description"], expected);
    let listed = client.read(ASSETS).await;
    assert_eq!(listed[1]["description"], expected);
}

#[tokio::test]
async fn an_asset_without_a_description_has_none() {
    let client = Client::new();

    for body in [
        json!({ "name": "Drill" }),
        json!({ "name": "Drill", "description": null }),
        json!({ "name": "Drill", "description": " \n " }),
    ] {
        let asset = client.create(body.clone()).await;
        assert_eq!(asset.get("description"), Some(&Value::Null), "{body}");
    }
}

#[tokio::test]
async fn a_description_can_be_changed_and_cleared_alone() {
    let client = Client::new();
    let garage = client
        .create(json!({ "name": "Garage", "is_container": true }))
        .await["id"]
        .clone();
    let drill = client
        .create(json!({ "name": "Drill", "description": "Corded", "parent_id": garage }))
        .await;
    let path = format!("{ASSETS}/{}", drill["id"]);

    for (change, expected) in [
        (json!("Cordless"), json!("Cordless")),
        (json!(null), json!(null)),
        (json!("Cordless again"), json!("Cordless again")),
        (json!("  "), json!(null)),
    ] {
        let body = json!({ "description": change });
        let (status, _) = client.send(Method::PATCH, &path, body).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let mut after = drill.clone();
        after["description"] = expected;
        assert_eq!(client.read(&path).await, after);
    }
}

#[tokio::test]
async fn changing_other_fields_keeps_the_description() {
    let client = Client::new();
    let garage = client
        .create(json!({ "name": "Garage", "is_container": true }))
        .await["id"]
        .clone();
    let drill = client
        .create(json!({ "name": "Drill", "description": "Corded" }))
        .await;
    let path = format!("{ASSETS}/{}", drill["id"]);

    for body in [
        json!({ "name": "Hammer drill" }),
        json!({ "parent_id": garage }),
    ] {
        let (status, _) = client.send(Method::PATCH, &path, body).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(client.read(&path).await["description"], json!("Corded"));
    }
}

#[tokio::test]
async fn text_search_matches_names_and_descriptions() {
    let client = Client::new();
    for body in [
        json!({ "name": "Drill", "description": "Cordless, 18V" }),
        json!({ "name": "Cordless kettle" }),
        json!({ "name": "Spanner", "description": "10mm" }),
    ] {
        client.create(body).await;
    }

    for (search, expected) in [
        (
            json!({ "text": " CORDLESS " }),
            vec!["Drill", "Cordless kettle"],
        ),
        (json!({ "text": "10mm" }), vec!["Spanner"]),
        (json!({ "text": "saw" }), vec![]),
        (json!({ "fuzzyname": "cordless" }), vec!["Cordless kettle"]),
    ] {
        let path = format!("{ASSETS}/search");
        let (status, body) = client.send(Method::POST, &path, search.clone()).await;
        assert_eq!(status, StatusCode::OK, "{search}");
        let names: Vec<_> = body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, expected, "{search}");
    }
}

#[tokio::test]
async fn a_blank_search_is_a_bad_request() {
    let client = Client::new();

    for search in [json!({}), json!({ "text": "  " })] {
        let path = format!("{ASSETS}/search");
        let (status, _) = client.send(Method::POST, &path, search).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
