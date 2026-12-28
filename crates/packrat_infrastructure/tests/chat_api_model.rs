use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use packrat_application::{
    DetailSuggestionError, DetailSuggestionPort, SuggestedDetails, SuggestionSource, ThingBox,
    TypedDetails,
};
use packrat_domain::draft::ModelProblem;
use packrat_domain::photo::Photo;
use packrat_domain::tag::TagName;
use packrat_infrastructure::{ChatApiModel, ChatApiSettings};
use serde_json::{Value, json};

const KEY: &str = "sk-very-secret";

#[derive(Clone)]
struct Received {
    path: String,
    headers: HeaderMap,
    body: Value,
}

struct Stub {
    base_url: String,
    received: Arc<Mutex<Vec<Received>>>,
}

impl Stub {
    async fn answering<F, R>(answer: F) -> Self
    where
        F: Fn() -> R + Clone + Send + Sync + 'static,
        R: IntoResponse + 'static,
    {
        let received = Arc::new(Mutex::new(Vec::new()));
        let log = received.clone();
        let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: Bytes| {
            log.lock().unwrap().push(Received {
                path: uri.to_string(),
                headers,
                body: serde_json::from_slice(&body).unwrap(),
            });
            let response = answer().into_response();
            async move { response }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { base_url, received }
    }

    async fn replying(content: Value) -> Self {
        let body = completion(&content.to_string());
        Self::answering(move || body.to_string()).await
    }

    fn model(&self) -> ChatApiModel {
        ChatApiModel::new(self.settings()).unwrap()
    }

    fn settings(&self) -> ChatApiSettings {
        ChatApiSettings {
            base_url: self.base_url.clone(),
            model: "some-model".into(),
            api_key: Some(KEY.into()),
            timeout: Duration::from_secs(5),
        }
    }

    fn only_request(&self) -> Received {
        let received = self.received.lock().unwrap();
        assert_eq!(received.len(), 1);
        received[0].clone()
    }
}

fn completion(content: &str) -> Value {
    json!({
        "id": "chatcmpl-1",
        "object": "chat.completion",
        "model": "some-model",
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": content },
            "finish_reason": "stop",
        }],
    })
}

fn spanner() -> Value {
    json!({
        "name": "Spanner",
        "description": "10 mm steel spanner",
        "tags": ["Tool"],
        "is_container": false,
    })
}

fn typed() -> SuggestionSource {
    SuggestionSource::Text(TypedDetails::parse("spaner", "10mm \"steel\"").unwrap())
}

async fn suggest(model: &ChatApiModel) -> Result<SuggestedDetails, DetailSuggestionError> {
    model
        .suggest_details(&typed(), &[TagName::from("Tool")])
        .await
}

#[tokio::test]
async fn typed_text_is_sent_with_a_schema_and_the_reply_is_read() {
    let stub = Stub::replying(spanner()).await;

    let details = suggest(&stub.model()).await.unwrap();

    assert_eq!(
        details,
        SuggestedDetails::new("Spanner", "10 mm steel spanner", &["Tool"], false)
    );
    let request = stub.only_request();
    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(
        request.headers[header::AUTHORIZATION],
        format!("Bearer {KEY}")
    );
    assert_eq!(request.body["model"], "some-model");
    assert_eq!(request.body["stream"], false);
    assert!(request.body["max_tokens"].as_u64().unwrap() > 0);
    assert_eq!(request.body["messages"][0]["role"], "system");
    assert_eq!(request.body["messages"][1]["role"], "user");
    let asked: Value =
        serde_json::from_str(request.body["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        asked,
        json!({
            "existing_tags": ["Tool"],
            "name": "spaner",
            "description": "10mm \"steel\"",
        })
    );
    let format = &request.body["response_format"];
    assert_eq!(format["type"], "json_schema");
    let schema = &format["json_schema"]["schema"];
    let mut fields: Vec<_> = schema["properties"].as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(fields, ["description", "is_container", "name", "tags"]);
    assert_eq!(schema["required"].as_array().unwrap().len(), 4);
    assert_eq!(schema["additionalProperties"], false);
}

#[tokio::test]
async fn a_photo_is_sent_as_a_data_url() {
    let stub = Stub::replying(spanner()).await;
    let photo = Photo::parse(vec![0xFF, 0xD8, 0xFF, 0x00]).unwrap();

    let details = stub
        .model()
        .suggest_details(&SuggestionSource::Photo(photo), &[TagName::from("Tool")])
        .await
        .unwrap();

    assert_eq!(details.name().unwrap().as_str(), "Spanner");
    let content = &stub.only_request().body["messages"][1]["content"];
    assert_eq!(content[0]["type"], "text");
    assert_eq!(
        serde_json::from_str::<Value>(content[0]["text"].as_str().unwrap()).unwrap(),
        json!({ "existing_tags": ["Tool"] })
    );
    assert_eq!(
        content[1],
        json!({ "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,/9j/AA==" } })
    );
    assert_eq!(content.as_array().unwrap().len(), 2);
}

fn drawer() -> Photo {
    Photo::parse(vec![0xFF, 0xD8, 0xFF, 0x00]).unwrap()
}

#[tokio::test]
async fn things_are_found_by_sending_only_the_photo_and_reading_the_boxes() {
    let stub = Stub::replying(json!({ "things": [
        { "label": "6 forks", "bbox_2d": [0, 250, 500, 1000] },
        { "label": "Tape measure", "bbox_2d": [600, 100, 725, 200] },
    ] }))
    .await;

    let things = stub.model().find_things(&drawer()).await.unwrap();

    let expected = [(0.0, 0.25, 0.5, 1.0), (0.6, 0.1, 0.725, 0.2)];
    let expected =
        expected.map(|(left, top, right, bottom)| ThingBox::new(left, top, right, bottom).unwrap());
    assert_eq!(things, expected);
    let request = stub.only_request();
    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(
        request.headers[header::AUTHORIZATION],
        format!("Bearer {KEY}")
    );
    assert_eq!(request.body["model"], "some-model");
    let instructions = request.body["messages"][0]["content"].as_str().unwrap();
    for part in ["bbox_2d", "from 0 to 1000", "Leave out the drawer"] {
        assert!(instructions.contains(part), "{part}");
    }
    assert_eq!(
        request.body["messages"][1]["content"],
        json!([{ "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,/9j/AA==" } }])
    );
    let schema = &request.body["response_format"]["json_schema"]["schema"];
    assert_eq!(schema["required"], json!(["things"]));
    assert_eq!(schema["properties"]["things"]["maxItems"], 30);
    let thing = &schema["properties"]["things"]["items"];
    assert_eq!(thing["required"], json!(["label", "bbox_2d"]));
    assert_eq!(thing["properties"]["bbox_2d"]["minItems"], 4);
    assert_eq!(thing["properties"]["bbox_2d"]["maxItems"], 4);
}

#[tokio::test]
async fn finding_nothing_is_a_usable_reply() {
    let stub = Stub::replying(json!({ "things": [] })).await;

    assert_eq!(stub.model().find_things(&drawer()).await, Ok(vec![]));
}

#[tokio::test]
async fn one_malformed_box_makes_the_whole_reply_unusable() {
    for (problem, bbox) in [
        ("no width", json!([300, 100, 300, 200])),
        ("no height", json!([100, 200, 300, 200])),
        ("left and right swapped", json!([300, 100, 100, 200])),
        ("top and bottom swapped", json!([100, 200, 300, 100])),
        ("starts outside", json!([-1, 100, 300, 200])),
        ("ends outside", json!([100, 100, 300, 1001])),
        ("too few edges", json!([100, 100, 300])),
        ("too many edges", json!([100, 100, 300, 200, 300])),
        ("not numbers", json!(["100", "100", "300", "200"])),
        ("missing", Value::Null),
    ] {
        let stub = Stub::replying(json!({ "things": [
            { "label": "Fork", "bbox_2d": [100, 100, 300, 200] },
            { "label": "Knife", "bbox_2d": bbox },
        ] }))
        .await;

        let result = stub.model().find_things(&drawer()).await;

        assert!(
            matches!(result, Err(DetailSuggestionError::InvalidReply(_))),
            "{problem}: {result:?}"
        );
    }
}

#[tokio::test]
async fn finding_things_tells_a_model_that_cannot_be_used_from_a_failed_request() {
    for (status, problem) in [
        (StatusCode::NOT_FOUND, Some(ModelProblem::Refused)),
        (StatusCode::BAD_GATEWAY, Some(ModelProblem::Unreachable)),
        (StatusCode::INTERNAL_SERVER_ERROR, None),
    ] {
        let stub = Stub::answering(move || status).await;

        let error = stub.model().find_things(&drawer()).await.unwrap_err();

        assert_eq!(error.model_problem(), problem);
    }
}

#[tokio::test]
async fn the_model_is_asked_to_count_identical_things_when_describing_a_photo() {
    let stub = Stub::replying(spanner()).await;

    suggest(&stub.model()).await.unwrap();

    let request = stub.only_request();
    let instructions = request.body["messages"][0]["content"].as_str().unwrap();
    assert!(instructions.contains("several identical things"));
    assert!(instructions.contains("how many there are"));
}

#[tokio::test]
async fn no_authorization_is_sent_without_a_key() {
    let stub = Stub::replying(spanner()).await;
    let settings = ChatApiSettings {
        api_key: None,
        base_url: format!("{}/", stub.base_url),
        ..stub.settings()
    };

    suggest(&ChatApiModel::new(settings).unwrap())
        .await
        .unwrap();

    let request = stub.only_request();
    assert_eq!(request.path, "/v1/chat/completions");
    assert!(!request.headers.contains_key(header::AUTHORIZATION));
}

#[tokio::test]
async fn malformed_replies_are_rejected() {
    let mut missing_field = spanner();
    missing_field.as_object_mut().unwrap().remove("tags");
    let mut wrong_type = spanner();
    wrong_type["is_container"] = json!("yes");
    let cut_off = &spanner().to_string()[..30];

    for body in [
        "not json".to_string(),
        json!({}).to_string(),
        json!({ "choices": [] }).to_string(),
        json!({ "choices": [{ "message": { "content": null } }] }).to_string(),
        completion("a spanner").to_string(),
        completion(cut_off).to_string(),
        completion(&missing_field.to_string()).to_string(),
        completion(&wrong_type.to_string()).to_string(),
        completion(&"x".repeat(1024 * 1024)).to_string(),
    ] {
        let sent = body.clone();
        let stub = Stub::answering(move || sent.clone()).await;
        let result = suggest(&stub.model()).await;
        assert!(
            matches!(result, Err(DetailSuggestionError::InvalidReply(_))),
            "{result:?} for {body:.200}"
        );
    }
}

#[tokio::test]
async fn an_endless_reply_is_cut_off() {
    let stub = Stub::answering(|| {
        let chunk = Bytes::from(vec![b' '; 64 * 1024]);
        Body::from_stream(Endless(chunk))
    })
    .await;

    let result = suggest(&stub.model()).await;

    assert!(matches!(
        result,
        Err(DetailSuggestionError::InvalidReply(_))
    ));
}

#[tokio::test]
async fn slow_replies_time_out() {
    for headers_first in [false, true] {
        let stub = if headers_first {
            Stub::answering(|| Body::from_stream(Stalled)).await
        } else {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
            tokio::spawn(async move {
                let _accepted = listener.accept().await;
                std::future::pending::<()>().await;
            });
            Stub {
                base_url,
                received: Arc::default(),
            }
        };
        let settings = ChatApiSettings {
            timeout: Duration::from_millis(200),
            ..stub.settings()
        };

        let result = suggest(&ChatApiModel::new(settings).unwrap()).await;

        assert_eq!(result, Err(DetailSuggestionError::TimedOut));
    }
}

#[tokio::test]
async fn error_responses_are_reported_without_their_body_or_the_key() {
    let stub = Stub::answering(|| -> Response {
        (
            StatusCode::UNAUTHORIZED,
            json!({ "error": { "message": format!("Incorrect API key provided: {KEY}") } })
                .to_string(),
        )
            .into_response()
    })
    .await;

    let error = suggest(&stub.model()).await.unwrap_err();

    assert!(matches!(error, DetailSuggestionError::Refused(_)));
    assert!(error.to_string().contains("401"), "{error}");
    assert!(!error.to_string().contains(KEY), "{error}");
}

#[tokio::test]
async fn answers_tell_a_model_that_cannot_be_used_from_a_failed_request() {
    type Kind = fn(String) -> DetailSuggestionError;
    let kinds: [(StatusCode, Kind); 7] = [
        (StatusCode::UNAUTHORIZED, DetailSuggestionError::Refused),
        (StatusCode::FORBIDDEN, DetailSuggestionError::Refused),
        (StatusCode::NOT_FOUND, DetailSuggestionError::Refused),
        (StatusCode::BAD_GATEWAY, DetailSuggestionError::Unreachable),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            DetailSuggestionError::Unreachable,
        ),
        (
            StatusCode::TOO_MANY_REQUESTS,
            DetailSuggestionError::Unavailable,
        ),
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            DetailSuggestionError::Unavailable,
        ),
    ];
    for (status, kind) in kinds {
        let stub = Stub::answering(move || status).await;

        let error = suggest(&stub.model()).await.unwrap_err();

        assert_eq!(error, kind(format!("it answered {status}")));
    }
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let elsewhere = Stub::replying(spanner()).await;
    let target = format!("{}/chat/completions", elsewhere.base_url);
    let stub = Stub::answering(move || {
        (
            StatusCode::TEMPORARY_REDIRECT,
            [(header::LOCATION, target.clone())],
        )
    })
    .await;

    let error = suggest(&stub.model()).await.unwrap_err();

    assert!(matches!(error, DetailSuggestionError::Unavailable(_)));
    assert!(elsewhere.received.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_server_that_is_switched_off_is_unreachable() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    drop(listener);
    let settings = ChatApiSettings {
        base_url,
        model: "some-model".into(),
        api_key: Some(KEY.into()),
        timeout: Duration::from_secs(5),
    };

    let error = suggest(&ChatApiModel::new(settings).unwrap())
        .await
        .unwrap_err();

    assert!(matches!(error, DetailSuggestionError::Unreachable(_)));
}

#[test]
fn unusable_settings_are_rejected_without_revealing_secrets() {
    for (base_url, api_key) in [
        ("localhost:11434/v1", None),
        ("not a url", None),
        ("ftp://localhost/v1", None),
        ("http://user:sk-very-secret@localhost/v1", None),
        ("http://localhost/v1?key=sk-very-secret", None),
        ("http://localhost/v1", Some("sk-very-secret\n")),
    ] {
        let error = ChatApiModel::new(ChatApiSettings {
            base_url: base_url.into(),
            model: "some-model".into(),
            api_key: api_key.map(Into::into),
            timeout: Duration::from_secs(5),
        })
        .err()
        .unwrap_or_else(|| panic!("{base_url} was accepted"));
        assert!(!error.contains(KEY), "{error}");
    }
}

struct Endless(Bytes);

impl futures_core::Stream for Endless {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Ready(Some(Ok(self.0.clone())))
    }
}

struct Stalled;

impl futures_core::Stream for Stalled {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Pending
    }
}
