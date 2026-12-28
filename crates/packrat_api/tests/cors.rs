mod support;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, header};
use support::TestApp;

const ALLOWED: &str = "https://app.example.com";

async fn headers(app: &TestApp, method: Method, origin: &str) -> HeaderMap {
    let request = Request::builder()
        .method(method)
        .uri("/api/login")
        .header(header::ORIGIN, origin)
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "PATCH")
        .header(
            header::ACCESS_CONTROL_REQUEST_HEADERS,
            "authorization,content-type",
        )
        .body(Body::empty())
        .unwrap();
    app.respond(request).await.headers().clone()
}

#[tokio::test]
async fn cross_origin_access_is_off_by_default() {
    let app = TestApp::new();

    for method in [Method::OPTIONS, Method::POST] {
        let headers = headers(&app, method, ALLOWED).await;
        assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    }
}

#[tokio::test]
async fn only_configured_origins_are_allowed() {
    let app = TestApp::with_cors_origins(&[ALLOWED]);

    let allowed = headers(&app, Method::OPTIONS, ALLOWED).await;
    assert_eq!(allowed[header::ACCESS_CONTROL_ALLOW_ORIGIN], ALLOWED);
    let methods = allowed[header::ACCESS_CONTROL_ALLOW_METHODS].to_str();
    assert!(methods.unwrap().contains("PATCH"));
    let names = allowed[header::ACCESS_CONTROL_ALLOW_HEADERS].to_str();
    assert!(names.unwrap().contains("authorization"));

    let other = headers(&app, Method::OPTIONS, "https://evil.example").await;
    assert!(!other.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
}
