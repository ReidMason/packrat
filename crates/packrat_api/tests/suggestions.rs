mod support;

use axum::http::{Method, StatusCode};
use packrat_application::{
    DetailSuggestionError, SuggestedDetails, SuggestionSource, TypedDetails,
};
use packrat_domain::PermissionSlug;
use serde_json::{Value, json};
use support::{FakeModel, TestApp};

const SUGGESTIONS: &str = "/api/tenants/1/suggestions";
const ASSETS: &str = "/api/tenants/1/assets";
const TAGS: &str = "/api/tenants/1/tags";

struct Client {
    app: TestApp,
    token: String,
}

impl Client {
    fn new(app: TestApp) -> Self {
        let token = app.sign_in();
        Self { app, token }
    }

    fn with_reply(reply: Result<SuggestedDetails, DetailSuggestionError>) -> Self {
        Self::new(TestApp::with_model(FakeModel::replying(reply)))
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn suggest(&self, body: Value) -> (StatusCode, Value) {
        self.send(Method::POST, SUGGESTIONS, body).await
    }

    async fn add_tag(&self, name: &str) {
        let (status, _) = self.send(Method::POST, TAGS, json!({ "name": name })).await;
        assert_eq!(status, StatusCode::OK);
    }

    async fn workspace_tags(&self) -> Vec<Value> {
        let path = format!("{TAGS}/search");
        let (_, body) = self.send(Method::POST, &path, json!({})).await;
        let tags = body["data"].as_array().unwrap();
        tags.iter().map(|tag| tag["name"].clone()).collect()
    }
}

fn details(name: &str, description: &str, tags: &[&str], is_container: bool) -> SuggestedDetails {
    SuggestedDetails::new(name, description, tags, is_container)
}

#[tokio::test]
async fn typed_text_gets_suggested_details_and_nothing_is_saved() {
    let client = Client::with_reply(Ok(details(
        "Toolbox",
        "Red steel toolbox",
        &["Storage"],
        true,
    )));

    let (status, body) = client
        .suggest(json!({ "name": "tool box", "description": "red" }))
        .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"],
        json!({
            "name": "Toolbox",
            "description": "Red steel toolbox",
            "tags": ["Storage"],
            "is_container": true,
        })
    );
    assert!(client.workspace_tags().await.is_empty());
    let (_, assets) = client.send(Method::GET, ASSETS, json!({})).await;
    assert_eq!(assets["data"], json!([]));
}

#[tokio::test]
async fn the_model_gets_the_typed_text_and_existing_tag_names() {
    let model = FakeModel::replying(Ok(details("Spanner", "", &[], false)));
    let client = Client::new(TestApp::with_model(model.clone()));
    client.add_tag("Tool").await;

    client
        .suggest(json!({ "name": " spaner ", "description": "10mm" }))
        .await;

    let typed = TypedDetails::parse("spaner", "10mm").unwrap();
    assert_eq!(
        model.asked(),
        [(SuggestionSource::Text(typed), vec!["Tool".to_string()])]
    );
}

#[tokio::test]
async fn the_number_and_length_of_tags_sent_to_the_model_are_limited() {
    let model = FakeModel::replying(Ok(details("Spanner", "", &["TAG 350"], false)));
    let client = Client::new(TestApp::with_model(model.clone()));
    let long = "x".repeat(51);
    client.add_tag(&long).await;
    for n in 1..=350 {
        client.add_tag(&format!("Tag {n}")).await;
    }

    let (_, body) = client.suggest(json!({ "name": "spanner" })).await;

    let sent = &model.asked()[0].1;
    assert_eq!(sent.len(), 300);
    assert!(!sent.contains(&long));
    assert_eq!(body["data"]["tags"], json!(["Tag 350"]));
}

#[tokio::test]
async fn suggested_tags_matching_existing_ones_use_them() {
    let client = Client::with_reply(Ok(details(
        "Camera",
        "",
        &[" pHOTOGRAPHY ", "Photography", "Lens"],
        false,
    )));
    client.add_tag("Photography").await;

    let (_, body) = client.suggest(json!({ "name": "camera" })).await;

    assert_eq!(body["data"]["tags"], json!(["Photography", "Lens"]));
    assert_eq!(client.workspace_tags().await, ["Photography"]);
}

#[tokio::test]
async fn blank_and_oversized_suggestions_are_left_out() {
    let many: Vec<String> = (1..=20).map(|n| format!("Tag {n}")).collect();
    let mut tags = vec!["  ", "Hand\ntool"];
    let long = "x".repeat(51);
    tags.push(&long);
    tags.extend(many.iter().map(String::as_str));
    let client = Client::with_reply(Ok(details(
        &"x".repeat(201),
        &"x".repeat(2001),
        &tags,
        false,
    )));

    let (status, body) = client.suggest(json!({ "name": "thing" })).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["data"],
        json!({
            "name": null,
            "description": null,
            "tags": ["Hand tool", "Tag 1", "Tag 2", "Tag 3", "Tag 4", "Tag 5", "Tag 6", "Tag 7"],
            "is_container": false,
        })
    );
}

#[tokio::test]
async fn text_must_be_present_and_within_the_limit() {
    let model = FakeModel::never_replying();
    let client = Client::new(TestApp::with_model(model.clone()));

    for (body, message) in [
        (json!({}), "type a name or description first"),
        (
            json!({ "name": " ", "description": "\n" }),
            "type a name or description first",
        ),
        (
            json!({ "name": "x", "description": "é".repeat(4000) }),
            "the name and description are too long to suggest from; the limit is 4000 characters",
        ),
    ] {
        let (status, body) = client.suggest(body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["message"], message);
    }
    let (status, _) = client
        .suggest(json!({ "name": "x".repeat(70 * 1024) }))
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(model.asked().is_empty());
}

#[tokio::test]
async fn model_failures_give_a_clear_message_without_the_cause() {
    for (error, expected, message) in [
        (
            DetailSuggestionError::TimedOut,
            StatusCode::GATEWAY_TIMEOUT,
            "the model took too long to reply; try again or carry on without it",
        ),
        (
            DetailSuggestionError::Unavailable("10.0.0.5 refused".into()),
            StatusCode::BAD_GATEWAY,
            "the model could not be used; try again or carry on without it",
        ),
        (
            DetailSuggestionError::Refused("it answered 401".into()),
            StatusCode::BAD_GATEWAY,
            "the model isn't working; ask whoever hosts Packrat to check its model settings, or carry on without it",
        ),
        (
            DetailSuggestionError::InvalidReply("expected value".into()),
            StatusCode::BAD_GATEWAY,
            "the model's reply could not be used; try again or carry on without it",
        ),
    ] {
        let client = Client::with_reply(Err(error));
        let (status, body) = client.suggest(json!({ "name": "spanner" })).await;
        assert_eq!(status, expected);
        assert_eq!(body, json!({ "error": { "message": message } }));
    }
}

#[tokio::test]
async fn suggesting_requires_permission_to_edit_assets() {
    let model = FakeModel::never_replying();
    let client = Client::new(TestApp::with_model(model.clone()));
    client.app.store.deny(PermissionSlug::AssetsWrite);

    let (status, _) = client.suggest(json!({ "name": "spanner" })).await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(model.asked().is_empty());
}

#[tokio::test]
async fn an_asset_can_be_saved_while_the_model_is_still_working() {
    let model = FakeModel::never_replying();
    let client = Client::new(TestApp::with_model(model.clone()));

    let typed = json!({ "name": "spanner" });
    let saving = async {
        while model.asked().is_empty() {
            tokio::task::yield_now().await;
        }
        client.send(Method::POST, ASSETS, typed.clone()).await
    };

    tokio::select! {
        _ = client.suggest(typed.clone()) => panic!("the model never replies"),
        (status, _) = saving => assert_eq!(status, StatusCode::CREATED),
    }
}

#[tokio::test]
async fn features_say_whether_a_model_is_set_up() {
    let with = Client::new(TestApp::with_model(FakeModel::never_replying()));
    let without = Client::new(TestApp::new());

    for (client, expected) in [(&with, true), (&without, false)] {
        let (status, body) = client.send(Method::GET, "/api/features", json!({})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"], json!({ "suggest_details": expected }));
    }

    let (status, body) = without.suggest(json!({ "name": "spanner" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body["error"]["message"],
        "this server has no model set up for suggestions"
    );
    let (status, _) = without
        .send(Method::POST, ASSETS, json!({ "name": "spanner" }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
}
