mod support;

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use packrat_application::{
    DetailSuggestionError, SuggestedDetails, SuggestionSource, TypedDetails,
};
use packrat_domain::PermissionSlug;
use serde_json::{Value, json};
use support::{FakeModel, TestApp};

const ASSETS: &str = "/api/tenants/1/assets";
const REVIEWS: &str = "/api/tenants/1/tag-reviews";

fn tags(names: &[&str]) -> Result<SuggestedDetails, DetailSuggestionError> {
    Ok(SuggestedDetails::new("Name", "Description", names, false))
}

struct Client {
    app: TestApp,
    token: String,
    model: Arc<FakeModel>,
}

impl Client {
    async fn suggesting(names: &[&str]) -> Self {
        let model = FakeModel::replying(tags(names));
        let app = TestApp::with_model(model.clone());
        let credentials = json!({ "email": "ada@example.com", "password": "correct horse" });
        app.post("/api/users", credentials).await;
        let token = app.sign_in();
        Self { app, token, model }
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn create(&self, body: Value) -> i64 {
        let (status, body) = self.send(Method::POST, ASSETS, body).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"]["id"].as_i64().unwrap()
    }

    async fn asset(&self, id: i64) -> Value {
        let path = format!("{ASSETS}/{id}");
        self.send(Method::GET, &path, json!({})).await.1["data"].clone()
    }

    async fn tags_of(&self, id: i64) -> Vec<String> {
        let asset = self.asset(id).await;
        let tags = asset["tags"].as_array().unwrap().iter();
        tags.map(|tag| tag["name"].as_str().unwrap().to_string())
            .collect()
    }

    async fn start(&self) {
        let (status, body) = self.send(Method::POST, REVIEWS, json!({})).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }

    async fn process_all(&self) {
        while self.app.process_next_draft().await {}
    }

    async fn reviews(&self) -> Value {
        let (status, body) = self.send(Method::GET, REVIEWS, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["data"].clone()
    }

    async fn accept(&self, id: &Value, tags: Value) -> StatusCode {
        let path = format!("{REVIEWS}/{id}/accept");
        let body = json!({ "tags": tags });
        self.send(Method::POST, &path, body).await.0
    }
}

#[tokio::test]
async fn every_asset_is_checked_and_nothing_changes_before_it_is_accepted() {
    let client = Client::suggesting(&["tool", "Electric"]).await;
    let tagged = client
        .create(json!({ "name": "Drill", "tags": ["Tool"] }))
        .await;
    let untagged = client.create(json!({ "name": "Saw" })).await;
    let before = (client.asset(tagged).await, client.asset(untagged).await);

    client.start().await;
    assert_eq!(client.reviews().await["waiting"], 2);
    client.process_all().await;

    let reviews = client.reviews().await;
    assert_eq!(reviews["waiting"], 0);
    let ready = reviews["ready"].as_array().unwrap();
    assert_eq!(ready[0]["asset"]["id"], tagged);
    assert_eq!(
        ready[0]["tags"],
        json!([{ "name": "Electric", "is_new": true }])
    );
    assert_eq!(ready[1]["asset"]["id"], untagged);
    assert_eq!(
        ready[1]["tags"],
        json!([{ "name": "Tool", "is_new": false }, { "name": "Electric", "is_new": true }])
    );
    let after = (client.asset(tagged).await, client.asset(untagged).await);
    assert_eq!(after, before);
}

#[tokio::test]
async fn the_model_is_only_told_about_the_asset() {
    let client = Client::suggesting(&["Electric"]).await;
    client
        .create(json!({ "name": "Drill", "description": "Blue", "tags": ["Tool"] }))
        .await;

    client.start().await;
    client.process_all().await;

    let drill = TypedDetails::parse("Drill", "Blue").unwrap();
    assert_eq!(client.model.asked(), [SuggestionSource::Text(drill)]);
}

#[tokio::test]
async fn only_accepted_tags_are_added() {
    let client = Client::suggesting(&["Electric", "Metal"]).await;
    let id = client
        .create(json!({ "name": "Drill", "tags": ["Tool"] }))
        .await;
    client.start().await;
    client.process_all().await;
    let review = client.reviews().await["ready"][0]["id"].clone();

    assert_eq!(
        client.accept(&review, json!([])).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        client.accept(&review, json!([" "])).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        client.accept(&review, json!(["Metal"])).await,
        StatusCode::NO_CONTENT
    );

    assert_eq!(client.tags_of(id).await, ["Metal", "Tool"]);
    assert_eq!(client.reviews().await["ready"], json!([]));
    assert_eq!(
        client.accept(&review, json!(["Electric"])).await,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn dismissed_tags_leave_the_asset_alone() {
    let client = Client::suggesting(&["Electric"]).await;
    let id = client.create(json!({ "name": "Drill" })).await;
    client.start().await;
    client.process_all().await;
    let review = client.reviews().await["ready"][0]["id"].clone();
    let path = format!("{REVIEWS}/{review}");

    let (status, _) = client.send(Method::DELETE, &path, json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (again, _) = client.send(Method::DELETE, &path, json!({})).await;
    assert_eq!(again, StatusCode::NOT_FOUND);

    assert_eq!(client.reviews().await["ready"], json!([]));
    assert!(client.tags_of(id).await.is_empty());
}

#[tokio::test]
async fn an_asset_with_nothing_to_add_is_not_listed() {
    let client = Client::suggesting(&["TOOL"]).await;
    client
        .create(json!({ "name": "Drill", "tags": ["Tool"] }))
        .await;

    client.start().await;
    client.process_all().await;

    let reviews = client.reviews().await;
    assert_eq!(
        (&reviews["waiting"], &reviews["ready"]),
        (&json!(0), &json!([]))
    );
}

#[tokio::test]
async fn tags_added_by_hand_since_are_not_offered_and_the_asset_can_be_checked_again() {
    let client = Client::suggesting(&["Electric"]).await;
    let id = client.create(json!({ "name": "Drill" })).await;
    client.start().await;
    client.process_all().await;
    let path = format!("{ASSETS}/{id}");
    let by_hand = json!({ "add_tags": ["electric"] });
    client.send(Method::PATCH, &path, by_hand).await;
    assert_eq!(client.reviews().await["ready"], json!([]));

    client.model.reply(tags(&["Metal"]));
    client.start().await;
    client.process_all().await;

    let ready = client.reviews().await["ready"].clone();
    assert_eq!(
        ready[0]["tags"],
        json!([{ "name": "Metal", "is_new": true }])
    );
}

#[tokio::test]
async fn starting_again_keeps_tags_still_to_review() {
    let client = Client::suggesting(&["Electric"]).await;
    client.create(json!({ "name": "Drill" })).await;
    client.start().await;
    client.process_all().await;
    let before = client.reviews().await;

    client.start().await;

    assert_eq!(client.reviews().await, before);
    assert!(!client.app.process_next_draft().await);
}

#[tokio::test]
async fn stopping_drops_what_is_left_but_keeps_finished_suggestions() {
    let client = Client::suggesting(&["Electric"]).await;
    client.create(json!({ "name": "Drill" })).await;
    client.create(json!({ "name": "Saw" })).await;
    client.start().await;
    client.app.process_next_draft().await;

    let (status, _) = client.send(Method::DELETE, REVIEWS, json!({})).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!client.app.process_next_draft().await);
    let reviews = client.reviews().await;
    assert_eq!(reviews["waiting"], 0);
    assert_eq!(reviews["ready"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn an_offline_model_keeps_assets_waiting() {
    let client = Client::suggesting(&["Electric"]).await;
    client.create(json!({ "name": "Drill" })).await;
    let offline = DetailSuggestionError::Unreachable("connection refused".into());
    client.model.reply(Err(offline));
    client.start().await;
    client.app.process_next_draft().await;

    let reviews = client.reviews().await;
    assert_eq!(
        (
            &reviews["waiting"],
            &reviews["retrying"],
            &reviews["model_problem"]
        ),
        (&json!(1), &json!(0), &json!("unreachable"))
    );

    client.model.reply(tags(&["Electric"]));
    client.process_all().await;
    let reviews = client.reviews().await;
    assert_eq!(reviews["model_problem"], Value::Null);
    assert_eq!(reviews["ready"].as_array().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_asset_that_keeps_failing_is_reported_and_can_be_started_again() {
    let client = Client::suggesting(&["Electric"]).await;
    client.create(json!({ "name": "Drill" })).await;
    client
        .model
        .reply(Err(DetailSuggestionError::InvalidReply("nonsense".into())));
    client.start().await;
    client.app.process_next_draft().await;
    let reviews = client.reviews().await;
    assert_eq!(
        (&reviews["waiting"], &reviews["retrying"]),
        (&json!(1), &json!(1))
    );

    for minutes in [1, 5, 15, 60, 240] {
        tokio::time::advance(std::time::Duration::from_secs(minutes * 60)).await;
        assert!(client.app.process_next_draft().await);
    }
    let reviews = client.reviews().await;
    assert_eq!(
        (&reviews["waiting"], &reviews["failed"]),
        (&json!(0), &json!(1))
    );

    client.model.reply(tags(&["Electric"]));
    client.start().await;
    client.process_all().await;
    let reviews = client.reviews().await;
    assert_eq!(reviews["failed"], 0);
    assert_eq!(reviews["ready"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn an_asset_deleted_meanwhile_is_skipped() {
    let client = Client::suggesting(&["Electric"]).await;
    let waiting = client.create(json!({ "name": "Drill" })).await;
    client.start().await;
    let path = format!("{ASSETS}/{waiting}");
    client.send(Method::DELETE, &path, json!({})).await;

    client.process_all().await;

    assert!(client.model.asked().is_empty());
    assert_eq!(client.reviews().await["ready"], json!([]));
}

#[tokio::test]
async fn a_server_without_a_model_refuses_to_start() {
    let client = Client::suggesting(&[]).await;
    let app = client.app.restarted(None);

    let (status, _) = app
        .send(Method::POST, REVIEWS, Some(&client.token), json!({}))
        .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn people_who_cannot_edit_assets_are_refused() {
    let client = Client::suggesting(&["Electric"]).await;
    client.app.store.deny(PermissionSlug::AssetsWrite);

    for (method, path) in [
        (Method::GET, REVIEWS.to_string()),
        (Method::POST, REVIEWS.to_string()),
        (Method::DELETE, REVIEWS.to_string()),
        (Method::DELETE, format!("{REVIEWS}/1")),
        (Method::POST, format!("{REVIEWS}/1/accept")),
    ] {
        let (status, _) = client.send(method, &path, json!({ "tags": ["A"] })).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
