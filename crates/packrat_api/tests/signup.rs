mod support;

use axum::http::StatusCode;
use serde_json::json;
use support::TestApp;

#[tokio::test]
async fn signup_creates_a_user_who_can_log_in() {
    let app = TestApp::new();
    let credentials = json!({ "email": "new@example.com", "password": "correct horse" });

    let (status, body) = app.post("/api/users", credentials.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["data"]["email"], "new@example.com");

    let (status, body) = app.post("/api/login", credentials).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body["data"]["token"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn signup_rejects_invalid_emails() {
    let app = TestApp::new();

    for (email, message) in [
        ("   ", "email must not be empty"),
        ("nope", "email must contain @"),
    ] {
        let (status, body) = app
            .post(
                "/api/users",
                json!({ "email": email, "password": "correct horse" }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["message"], message);
    }
}

#[tokio::test]
async fn signup_with_a_registered_email_conflicts() {
    let app = TestApp::new();
    let credentials = json!({ "email": "dup@example.com", "password": "correct horse" });
    app.post("/api/users", credentials.clone()).await;

    let (status, body) = app.post("/api/users", credentials).await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["message"], "email already registered");
}

#[tokio::test]
async fn signup_that_loses_a_race_conflicts() {
    let app = TestApp::new();
    let credentials = json!({ "email": "race@example.com", "password": "correct horse" });
    app.post("/api/users", credentials.clone()).await;
    app.store.hide_users_from_queries();

    let (status, _) = app.post("/api/users", credentials).await;

    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn passwords_with_surrounding_whitespace_work_exactly_as_entered() {
    let app = TestApp::new();
    let signup = json!({ "email": "a@example.com", "password": "  correct horse " });
    let (status, _) = app.post("/api/users", signup.clone()).await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = app.post("/api/login", signup).await;
    assert_eq!(status, StatusCode::OK);

    let trimmed = json!({ "email": "a@example.com", "password": "correct horse" });
    let (status, _) = app.post("/api/login", trimmed).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn signup_rejects_empty_and_short_passwords() {
    let app = TestApp::new();

    for password in ["", "1234567"] {
        let signup = json!({ "email": "a@example.com", "password": password });
        let (status, body) = app.post("/api/users", signup).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            body["error"]["message"],
            "password must be at least 8 characters"
        );
    }
}

#[tokio::test]
async fn signup_can_be_disabled() {
    let app = TestApp::with_signup_disabled();
    let signup = json!({ "email": "new@example.com", "password": "correct horse" });

    let (status, body) = app.post("/api/users", signup).await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["message"], "signup is disabled");
}
