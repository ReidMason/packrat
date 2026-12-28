mod support;

use std::io::Cursor;

use axum::body::Body;
use axum::http::{HeaderMap, Method, StatusCode, header};
use image::{ImageFormat, Rgb, RgbImage};
use packrat_domain::PermissionSlug;
use serde_json::{Value, json};
use support::TestApp;

const DRAFTS: &str = "/api/tenants/1/drafts";
const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0 a spanner";

struct Client {
    app: TestApp,
    token: String,
}

impl Client {
    async fn new() -> Self {
        let app = TestApp::new();
        let token = Self::member(&app, "ada@example.com").await;
        Self { app, token }
    }

    async fn member(app: &TestApp, email: &str) -> String {
        let credentials = json!({ "email": email, "password": "correct horse" });
        let (status, _) = app.post("/api/users", credentials.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        let (status, body) = app.post("/api/login", credentials).await;
        assert_eq!(status, StatusCode::OK);
        body["data"]["token"].as_str().unwrap().to_string()
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.send(Method::GET, path, json!({})).await
    }

    async fn upload_to(&self, path: &str, photo: impl Into<Body>) -> (StatusCode, Value) {
        let (status, _, body) = self
            .app
            .send_raw(
                Method::POST,
                path,
                Some(&self.token),
                "image/jpeg",
                photo.into(),
            )
            .await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn draft(&self) -> i64 {
        let (status, body) = self.upload_to(DRAFTS, JPEG).await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn asset(&self, tenant_id: i64, is_container: bool) -> i64 {
        let path = format!("/api/tenants/{tenant_id}/assets");
        let asset = json!({ "name": "Drawer", "is_container": is_container });
        let (status, body) = self.send(Method::POST, &path, asset).await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn edit(&self, draft: i64, changes: Value) -> (StatusCode, Value) {
        let path = format!("{DRAFTS}/{draft}");
        self.send(Method::PATCH, &path, changes).await
    }

    async fn approve(&self, draft: i64) -> (StatusCode, Value) {
        let path = format!("{DRAFTS}/{draft}/approve");
        self.send(Method::POST, &path, json!({})).await
    }

    async fn approve_into(&self, draft: i64, location: Value) -> (StatusCode, Value) {
        let path = format!("{DRAFTS}/{draft}/approve");
        let shown = json!({ "location_id": location });
        self.send(Method::POST, &path, shown).await
    }

    async fn approve_as_shown(&self, draft: i64, shown: &Value) -> (StatusCode, Value) {
        let path = format!("{DRAFTS}/{draft}/approve");
        let shown = json!({ "location_id": null, "revision": shown["revision"] });
        self.send(Method::POST, &path, shown).await
    }

    async fn show(&self, draft: i64) -> Value {
        let (status, body) = self.get(&format!("{DRAFTS}/{draft}")).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].clone()
    }

    async fn locations(&self) -> Value {
        let (status, body) = self.get(&format!("{DRAFTS}/locations")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["data"].clone()
    }

    async fn container(&self, name: &str) -> i64 {
        let container = json!({ "name": name, "is_container": true });
        let (status, body) = self
            .send(Method::POST, "/api/tenants/1/assets", container)
            .await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn named_draft(&self, name: &str, tags: &[&str]) -> i64 {
        let draft = self.draft().await;
        let (status, _) = self
            .edit(draft, json!({ "name": name, "tags": tags }))
            .await;
        assert_eq!(status, StatusCode::OK);
        draft
    }

    async fn details(&self, draft: i64) -> Value {
        let (status, body) = self.get(&format!("{DRAFTS}/{draft}")).await;
        assert_eq!(status, StatusCode::OK);
        let mut details = body["data"].clone();
        for key in [
            "id",
            "tenant_id",
            "added_by",
            "created",
            "state",
            "retrying",
            "revision",
            "model_problem",
        ] {
            details.as_object_mut().unwrap().remove(key);
        }
        details
    }

    async fn asset_photo(&self, tenant_id: i64, asset: i64) -> (StatusCode, HeaderMap, Vec<u8>) {
        let path = format!("/api/tenants/{tenant_id}/assets/{asset}/photo");
        self.app
            .send_raw(
                Method::GET,
                &path,
                Some(&self.token),
                "application/json",
                Body::empty(),
            )
            .await
    }

    async fn photo(&self, draft: i64) -> (StatusCode, HeaderMap, Vec<u8>) {
        let path = format!("{DRAFTS}/{draft}/photo");
        self.app
            .send_raw(
                Method::GET,
                &path,
                Some(&self.token),
                "application/json",
                Body::empty(),
            )
            .await
    }
}

#[tokio::test]
async fn an_uploaded_photo_becomes_a_draft_that_can_be_viewed() {
    let client = Client::new().await;

    let (status, created) = client.upload_to(DRAFTS, JPEG).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["data"]["added_by"], "ada@example.com");
    assert_eq!(created["data"]["location_id"], Value::Null);
    assert_eq!(created["data"]["edited_fields"], json!([]));
    let id = created["data"]["id"].as_i64().unwrap();
    assert_eq!(
        client.get(&format!("{DRAFTS}/{id}")).await,
        (StatusCode::OK, created)
    );
    let (status, headers, bytes) = client.photo(id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(bytes, JPEG);
}

#[tokio::test]
async fn a_location_chosen_at_upload_is_kept_on_the_draft_as_a_persons_choice() {
    let client = Client::new().await;
    let drawer = client.asset(1, true).await;

    let (status, created) = client
        .upload_to(&format!("{DRAFTS}?location_id={drawer}"), JPEG)
        .await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["data"]["location_id"], drawer);
    assert_eq!(created["data"]["edited_fields"], json!(["location"]));
    let id = created["data"]["id"].as_i64().unwrap();
    let (_, opened) = client.get(&format!("{DRAFTS}/{id}")).await;
    assert_eq!(opened, created);
}

#[tokio::test]
async fn an_unusable_location_is_refused_without_adding_a_draft() {
    let client = Client::new().await;
    let spanner = client.asset(1, false).await;
    let elsewhere = client.asset(2, true).await;
    let deleted = client.asset(1, true).await;
    let path = format!("/api/tenants/1/assets/{deleted}");
    client.send(Method::DELETE, &path, json!({})).await;
    let missing = "location not found; choose another container";

    for (location, status, message) in [
        (
            spanner,
            StatusCode::CONFLICT,
            "that location is not a container; choose another",
        ),
        (elsewhere, StatusCode::BAD_REQUEST, missing),
        (deleted, StatusCode::BAD_REQUEST, missing),
        (999, StatusCode::BAD_REQUEST, missing),
    ] {
        let path = format!("{DRAFTS}?location_id={location}");
        let (actual, body) = client.upload_to(&path, JPEG).await;
        assert_eq!(actual, status);
        assert_eq!(body["error"]["message"], message);
    }

    let (_, inbox) = client.get(DRAFTS).await;
    assert_eq!(inbox["data"], json!([]));
}

#[tokio::test]
async fn accepts_each_supported_type_whatever_the_sender_claims() {
    let client = Client::new().await;

    for (photo, media_type) in [
        (JPEG, "image/jpeg"),
        (b"\x89PNG\r\n\x1a\n a spanner", "image/png"),
        (b"RIFF\x10\0\0\0WEBPVP8 a spanner", "image/webp"),
    ] {
        let (status, body) = client.upload_to(DRAFTS, photo).await;
        assert_eq!(status, StatusCode::CREATED, "{media_type}");
        let id = body["data"]["id"].as_i64().unwrap();
        let (_, headers, _) = client.photo(id).await;
        assert_eq!(headers[header::CONTENT_TYPE], media_type);
    }
}

#[tokio::test]
async fn rejects_unsupported_types_and_oversized_photos_with_clear_messages() {
    let client = Client::new().await;
    const LIMIT: usize = 5 * 1024 * 1024;
    let photo_of = |size: usize| {
        let mut photo = JPEG.to_vec();
        photo.resize(size, 0);
        photo
    };
    let unsupported = "unsupported photo type; use a JPEG, PNG or WebP image";
    let too_large = "photo is too large; the limit is 5 MB";

    for (photo, status, message) in [
        (
            b"GIF89a".to_vec(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            unsupported,
        ),
        (vec![], StatusCode::UNSUPPORTED_MEDIA_TYPE, unsupported),
        (
            photo_of(LIMIT + 1),
            StatusCode::PAYLOAD_TOO_LARGE,
            too_large,
        ),
    ] {
        let (actual, body) = client.upload_to(DRAFTS, photo).await;
        assert_eq!(actual, status);
        assert_eq!(body["error"]["message"], message);
    }

    let (status, _) = client.upload_to(DRAFTS, photo_of(LIMIT)).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn the_inbox_lists_every_draft_in_the_workspace_with_who_added_it() {
    let mut client = Client::new().await;
    let from_ada = client.draft().await;
    client.token = Client::member(&client.app, "grace@example.com").await;
    let from_grace = client.draft().await;
    client.upload_to("/api/tenants/2/drafts", JPEG).await;

    let (status, body) = client.get(DRAFTS).await;

    assert_eq!(status, StatusCode::OK);
    let listed: Vec<_> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["id"].as_i64().unwrap(), d["added_by"].as_str().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            (from_ada, "ada@example.com"),
            (from_grace, "grace@example.com")
        ]
    );
}

#[tokio::test]
async fn discarding_a_draft_removes_it_and_its_photo() {
    let client = Client::new().await;
    let kept = client.draft().await;
    let discarded = client.draft().await;
    let path = format!("{DRAFTS}/{discarded}");

    let (status, _) = client.send(Method::DELETE, &path, json!({})).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(client.get(&path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(client.photo(discarded).await.0, StatusCode::NOT_FOUND);
    let (_, inbox) = client.get(DRAFTS).await;
    assert_eq!(inbox["data"].as_array().unwrap().len(), 1);
    assert_eq!(client.photo(kept).await.0, StatusCode::OK);

    let (status, body) = client.send(Method::DELETE, &path, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body["error"]["message"],
        "draft not found; someone may have already handled it"
    );
}

#[tokio::test]
async fn rotating_a_photo_turns_it_a_quarter_clockwise_and_the_asset_keeps_it() {
    let client = Client::new().await;
    let mut picture = RgbImage::from_pixel(80, 40, Rgb([240, 240, 240]));
    for (x, _, pixel) in picture.enumerate_pixels_mut() {
        if x < 20 {
            *pixel = Rgb([220, 20, 20]);
        }
    }
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png).unwrap();
    let (_, body) = client.upload_to(DRAFTS, png.into_inner()).await;
    let id = body["data"]["id"].as_i64().unwrap();
    let path = format!("{DRAFTS}/{id}/photo/rotate");

    let (status, _) = client.send(Method::POST, &path, json!({})).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, _, bytes) = client.photo(id).await;
    let rotated = image::load_from_memory(&bytes).unwrap().into_rgb8();
    assert_eq!(rotated.dimensions(), (40, 80));
    assert!(
        rotated.get_pixel(20, 5)[1] < 80,
        "the left should be at the top"
    );
    assert!(rotated.get_pixel(20, 70)[1] > 200);
    client.edit(id, json!({ "name": "Razor" })).await;
    let (_, asset) = client.approve(id).await;
    let asset = asset["data"]["id"].as_i64().unwrap();
    assert_eq!(client.asset_photo(1, asset).await.2, bytes);
}

#[tokio::test]
async fn a_photo_that_cannot_be_read_is_not_rotated() {
    let client = Client::new().await;
    let id = client.draft().await;
    let path = format!("{DRAFTS}/{id}/photo/rotate");

    let (status, body) = client.send(Method::POST, &path, json!({})).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["message"], "this photo can't be rotated");
    assert_eq!(client.photo(id).await.2, JPEG);
}

#[tokio::test]
async fn drafts_require_permission_to_edit_assets() {
    let client = Client::new().await;
    let draft = format!("{DRAFTS}/{}", client.draft().await);
    client.app.store.deny(PermissionSlug::AssetsWrite);

    let (status, _) = client.upload_to(DRAFTS, JPEG).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for (method, path) in [
        (Method::GET, DRAFTS.to_string()),
        (Method::GET, format!("{DRAFTS}/locations")),
        (Method::GET, draft.clone()),
        (Method::GET, format!("{draft}/photo")),
        (Method::PATCH, draft.clone()),
        (Method::POST, format!("{draft}/approve")),
        (Method::POST, format!("{draft}/retry")),
        (Method::POST, format!("{draft}/photo/rotate")),
        (Method::POST, format!("{DRAFTS}/retry")),
        (Method::DELETE, draft),
    ] {
        let (status, _) = client.send(method.clone(), &path, json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}

#[tokio::test]
async fn a_draft_cannot_be_reached_through_another_workspace() {
    let client = Client::new().await;
    let id = client.draft().await;
    let elsewhere = format!("/api/tenants/2/drafts/{id}");

    for (method, path) in [
        (Method::GET, elsewhere.clone()),
        (Method::GET, format!("{elsewhere}/photo")),
        (Method::PATCH, elsewhere.clone()),
        (Method::POST, format!("{elsewhere}/approve")),
        (Method::POST, format!("{elsewhere}/retry")),
        (Method::POST, format!("{elsewhere}/photo/rotate")),
        (Method::DELETE, elsewhere),
    ] {
        let (status, _) = client.send(method.clone(), &path, json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    assert_eq!(client.photo(id).await.0, StatusCode::OK);
}

#[tokio::test]
async fn drafts_stay_out_of_asset_lists_and_search() {
    let client = Client::new().await;
    client.draft().await;

    let (_, listed) = client.get("/api/tenants/1/assets").await;
    let search = json!({ "fuzzyname": "a" });
    let (_, found) = client
        .send(Method::POST, "/api/tenants/1/assets/search", search)
        .await;

    assert_eq!(listed["data"], json!([]));
    assert_eq!(found["data"], json!([]));
}

#[tokio::test]
async fn a_new_draft_has_blank_details_that_nobody_has_edited() {
    let client = Client::new().await;
    let draft = client.draft().await;

    assert_eq!(
        client.details(draft).await,
        json!({
            "name": null, "description": null, "tags": [], "location_id": null,
            "is_container": false, "edited_fields": [],
        })
    );
}

#[tokio::test]
async fn every_detail_of_a_draft_can_be_edited() {
    let client = Client::new().await;
    let drawer = client.asset(1, true).await;
    let draft = client.draft().await;

    let (status, _) = client
        .edit(
            draft,
            json!({
                "name": " Toolbox ", "description": " Red ", "tags": ["Tool", "metal"],
                "location_id": drawer, "is_container": true,
            }),
        )
        .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        client.details(draft).await,
        json!({
            "name": "Toolbox", "description": "Red", "tags": ["Tool", "metal"],
            "location_id": drawer, "is_container": true,
            "edited_fields": ["name", "description", "tags", "location", "is_container"],
        })
    );
    let (_, tags) = client
        .send(Method::POST, "/api/tenants/1/tags/search", json!({}))
        .await;
    assert_eq!(tags["data"], json!([]), "tags are only created on approval");
}

#[tokio::test]
async fn an_edit_changes_and_records_only_the_fields_it_names() {
    let client = Client::new().await;
    let draft = client.draft().await;

    client.edit(draft, json!({ "name": "Spanner" })).await;
    client.edit(draft, json!({ "tags": ["Tool"] })).await;
    client.edit(draft, json!({})).await;

    let details = client.details(draft).await;
    assert_eq!(details["name"], "Spanner");
    assert_eq!(details["tags"], json!(["Tool"]));
    assert_eq!(details["edited_fields"], json!(["name", "tags"]));
}

#[tokio::test]
async fn a_detail_cleared_on_purpose_still_counts_as_edited() {
    let client = Client::new().await;
    let drawer = client.asset(1, true).await;

    for cleared in [json!(null), json!("  ")] {
        let draft = client.draft().await;
        client
            .edit(
                draft,
                json!({ "name": "Drill", "description": "Red", "location_id": drawer }),
            )
            .await;
        let (status, _) = client
            .edit(
                draft,
                json!({
                    "name": cleared, "description": cleared, "tags": [], "location_id": null,
                    "is_container": false,
                }),
            )
            .await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            client.details(draft).await,
            json!({
                "name": null, "description": null, "tags": [], "location_id": null,
                "is_container": false,
                "edited_fields": ["name", "description", "tags", "location", "is_container"],
            })
        );
    }
}

#[tokio::test]
async fn an_unusable_edit_changes_nothing() {
    let client = Client::new().await;
    let spanner = client.asset(1, false).await;
    let draft = client.draft().await;
    let before = client.details(draft).await;

    for (changes, status) in [
        (
            json!({ "name": "Bolt", "location_id": spanner }),
            StatusCode::CONFLICT,
        ),
        (
            json!({ "name": "Bolt", "location_id": 999 }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "name": "Bolt", "tags": [" "] }),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        assert_eq!(client.edit(draft, changes).await.0, status);
        assert_eq!(client.details(draft).await, before);
    }
}

#[tokio::test]
async fn approving_a_draft_turns_it_into_an_asset_with_its_photo() {
    let client = Client::new().await;
    let drawer = client.asset(1, true).await;
    let draft = client.draft().await;
    client
        .edit(
            draft,
            json!({
                "name": "Toolbox", "description": "Red", "tags": ["Tool"],
                "location_id": drawer, "is_container": true,
            }),
        )
        .await;

    let (status, approved) = client.approve(draft).await;

    assert_eq!(status, StatusCode::CREATED);
    let asset = &approved["data"];
    assert_eq!(asset["name"], "Toolbox");
    assert_eq!(asset["description"], "Red");
    assert_eq!(asset["tags"][0]["name"], "Tool");
    assert_eq!(asset["parent_id"], drawer);
    assert_eq!(asset["is_container"], true);
    assert_eq!(asset["has_photo"], true);
    let id = asset["id"].as_i64().unwrap();
    let (_, stored) = client.get(&format!("/api/tenants/1/assets/{id}")).await;
    assert_eq!(stored, approved);

    let (status, headers, bytes) = client.asset_photo(1, id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(bytes, JPEG);
    let (_, inbox) = client.get(DRAFTS).await;
    assert_eq!(inbox["data"], json!([]));
}

#[tokio::test]
async fn approving_needs_a_name_but_not_a_location() {
    let client = Client::new().await;
    let draft = client.draft().await;

    let (status, body) = client.approve(draft).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["error"]["message"],
        "a draft needs a name before it can be approved"
    );

    client.edit(draft, json!({ "name": "Spanner" })).await;
    let (status, body) = client.approve(draft).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["data"]["parent_id"], Value::Null);
}

#[tokio::test]
async fn a_draft_someone_else_approved_was_already_handled() {
    let mut client = Client::new().await;
    let draft = client.draft().await;
    client.edit(draft, json!({ "name": "Spanner" })).await;
    client.approve(draft).await;
    client.token = Client::member(&client.app, "grace@example.com").await;

    let path = format!("{DRAFTS}/{draft}");
    let discard = client.send(Method::DELETE, &path, json!({}));
    for (status, body) in [
        client.approve(draft).await,
        client.edit(draft, json!({ "name": "Drill" })).await,
        discard.await,
    ] {
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            body["error"]["message"],
            "draft not found; someone may have already handled it"
        );
    }

    let (_, assets) = client.get("/api/tenants/1/assets").await;
    assert_eq!(assets["data"].as_array().unwrap().len(), 1);
    let id = assets["data"][0]["id"].as_i64().unwrap();
    assert_eq!(client.asset_photo(1, id).await.0, StatusCode::OK);
}

#[tokio::test]
async fn approving_into_a_location_that_became_unusable_keeps_the_draft() {
    let client = Client::new().await;
    let deleted = client.asset(1, true).await;
    let unmarked = client.asset(1, true).await;
    let mut drafts = vec![];
    for location in [deleted, unmarked] {
        let draft = client.draft().await;
        let changes = json!({ "name": "Spanner", "location_id": location, "tags": ["Tool"] });
        client.edit(draft, changes).await;
        drafts.push(draft);
    }
    let path = |asset| format!("/api/tenants/1/assets/{asset}");
    client.send(Method::DELETE, &path(deleted), json!({})).await;
    let unmark = json!({ "is_container": false });
    client.send(Method::PATCH, &path(unmarked), unmark).await;

    for (draft, status, message) in [
        (
            drafts[0],
            StatusCode::BAD_REQUEST,
            "location not found; choose another container",
        ),
        (
            drafts[1],
            StatusCode::CONFLICT,
            "that location is not a container; choose another",
        ),
    ] {
        let (actual, body) = client.approve(draft).await;
        assert_eq!(actual, status);
        assert_eq!(body["error"]["message"], message);
        assert_eq!(client.photo(draft).await.0, StatusCode::OK);

        let renamed = client.edit(draft, json!({ "name": "Wrench" })).await;
        assert_eq!(renamed.0, StatusCode::OK);
        client.edit(draft, json!({ "location_id": null })).await;
        assert_eq!(client.approve(draft).await.0, StatusCode::CREATED);
    }
}

#[tokio::test]
async fn an_asset_photo_is_shown_only_to_people_who_can_read_the_workspace() {
    let client = Client::new().await;
    let draft = client.draft().await;
    client.edit(draft, json!({ "name": "Spanner" })).await;
    let (_, approved) = client.approve(draft).await;
    let id = approved["data"]["id"].as_i64().unwrap();
    let without_photo = client.asset(1, false).await;

    client.app.store.deny(PermissionSlug::AssetsWrite);
    assert_eq!(client.asset_photo(1, id).await.0, StatusCode::OK);
    assert_eq!(client.asset_photo(2, id).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        client.asset_photo(1, without_photo).await.0,
        StatusCode::NOT_FOUND
    );
    let path = format!("/api/tenants/1/assets/{id}/photo");
    let (status, _) = client.app.send(Method::GET, &path, None, json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    client.app.store.deny(PermissionSlug::AssetsRead);
    assert_eq!(client.asset_photo(1, id).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn approving_with_a_location_uses_it_instead_of_the_drafts_own() {
    let client = Client::new().await;
    let stored = client.asset(1, true).await;
    let shown = client.asset(1, true).await;

    for location in [json!(shown), json!(null)] {
        let draft = client.draft().await;
        let changes = json!({ "name": "Spanner", "location_id": stored });
        client.edit(draft, changes).await;

        let (status, approved) = client.approve_into(draft, location.clone()).await;

        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(approved["data"]["parent_id"], location);
    }
}

#[tokio::test]
async fn a_location_given_for_an_approval_that_fails_is_not_kept_on_the_draft() {
    let client = Client::new().await;
    let drawer = client.asset(1, true).await;
    let spanner = client.asset(1, false).await;
    let draft = client.draft().await;

    let (status, _) = client.approve_into(draft, json!(drawer)).await;
    assert_eq!(status, StatusCode::CONFLICT, "it has no name");
    client.edit(draft, json!({ "name": "Drill" })).await;
    for (location, status) in [
        (spanner, StatusCode::CONFLICT),
        (999, StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(client.approve_into(draft, json!(location)).await.0, status);
    }

    let details = client.details(draft).await;
    assert_eq!(details["location_id"], Value::Null);
    assert_eq!(details["edited_fields"], json!(["name"]));
}

#[tokio::test]
async fn approving_a_draft_improves_the_suggestions_for_the_rest() {
    let client = Client::new().await;
    let loft = client.container("Loft").await;
    for name in ["Drawer", "Shed"] {
        client.container(name).await;
    }
    let first = client.named_draft("Tent", &["Camping"]).await;
    let second = client.named_draft("Lantern", &["Camping"]).await;
    assert_eq!(
        client.locations().await,
        json!([
            { "draft_id": first, "state": "none" },
            { "draft_id": second, "state": "none" },
        ]),
        "drafts are not evidence for each other"
    );

    client.approve_into(first, json!(loft)).await;

    assert_eq!(
        client.locations().await,
        json!([{
            "draft_id": second, "state": "suggested", "id": loft, "name": "Loft",
            "reasons": ["Holds 1 thing tagged Camping"],
        }])
    );
    let details = client.details(second).await;
    assert_eq!(details["location_id"], Value::Null);
    assert_eq!(details["edited_fields"], json!(["name", "tags"]));
}

#[tokio::test]
async fn a_draft_with_a_chosen_location_is_not_an_example_of_what_belongs_there() {
    let client = Client::new().await;
    let loft = client.container("Loft").await;
    client.container("Drawer").await;
    let placed = client.named_draft("Tent", &["Camping"]).await;
    client.edit(placed, json!({ "location_id": loft })).await;
    let tent = json!({ "name": "Tent", "tags": ["Camping"] });

    let (_, suggested) = client
        .send(Method::POST, "/api/tenants/1/locations/suggestions", tent)
        .await;

    assert_eq!(suggested["data"], json!([]));
}

#[tokio::test]
async fn a_chosen_location_is_never_replaced_by_a_suggestion() {
    let client = Client::new().await;
    let loft = client.container("Loft").await;
    let drawer = client.container("Drawer").await;
    let shed = client.container("Shed").await;
    let tent = client.named_draft("Tent", &["Camping"]).await;
    client.approve_into(tent, json!(loft)).await;
    let picked = client.named_draft("Lantern", &["Camping"]).await;
    client.edit(picked, json!({ "location_id": drawer })).await;
    let (_, batch) = client
        .upload_to(&format!("{DRAFTS}?location_id={drawer}"), JPEG)
        .await;
    let batch = batch["data"]["id"].as_i64().unwrap();
    client.edit(batch, json!({ "tags": ["Camping"] })).await;
    let nowhere = client.named_draft("Stove", &["Camping"]).await;
    client.edit(nowhere, json!({ "location_id": null })).await;
    let removed = client.named_draft("Mat", &["Camping"]).await;
    client.edit(removed, json!({ "location_id": shed })).await;
    let unmark = json!({ "is_container": false });
    let path = format!("/api/tenants/1/assets/{shed}");
    client.send(Method::PATCH, &path, unmark).await;

    assert_eq!(
        client.locations().await,
        json!([
            { "draft_id": picked, "state": "chosen", "id": drawer, "name": "Drawer" },
            { "draft_id": batch, "state": "chosen", "id": drawer, "name": "Drawer" },
            { "draft_id": nowhere, "state": "none" },
            { "draft_id": removed, "state": "unavailable" },
        ])
    );
}

#[tokio::test]
async fn approving_what_someone_else_changed_since_is_refused_and_keeps_the_draft() {
    let client = Client::new().await;
    let drawer = client.asset(1, true).await;
    let draft = client.named_draft("Spanner", &[]).await;

    for change in [
        json!({ "location_id": drawer }),
        json!({ "name": "Wrench" }),
        json!({ "tags": ["Tool"] }),
    ] {
        let shown = client.show(draft).await;
        client.edit(draft, change).await;

        let (status, body) = client.approve_as_shown(draft, &shown).await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body["error"]["message"],
            "this draft changed since you last saw it; check it and approve it again"
        );
    }

    let shown = client.show(draft).await;
    assert_eq!(shown["location_id"], drawer);
    assert_eq!(shown["name"], "Wrench");
    let (status, _) = client.approve_as_shown(draft, &shown).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn an_edit_says_which_revision_it_made() {
    let client = Client::new().await;
    let draft = client.draft().await;
    let before = client.show(draft).await["revision"].as_i64().unwrap();

    let (status, edited) = client.edit(draft, json!({ "name": "Spanner" })).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited["data"]["revision"], before + 1);
    assert_eq!(client.show(draft).await["revision"], before + 1);
    let (status, _) = client.approve_as_shown(draft, &edited["data"]).await;
    assert_eq!(status, StatusCode::CREATED);
}
