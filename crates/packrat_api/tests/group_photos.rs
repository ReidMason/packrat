mod support;

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use packrat_application::{DetailSuggestionError, SuggestedDetails, SuggestionSource, ThingBox};
use packrat_domain::PermissionSlug;
use serde_json::{Value, json};
use support::{FakeModel, TestApp};

const DRAFTS: &str = "/api/tenants/1/drafts";
const GROUP_PHOTOS: &str = "/api/tenants/1/group-photos";
const SEVERAL: &str = "/api/tenants/1/drafts?several_things=true";
const MINUTE: Duration = Duration::from_secs(60);

const TABLE: Rgb<u8> = Rgb([240, 240, 240]);
const RED: Rgb<u8> = Rgb([220, 20, 20]);
const GREEN: Rgb<u8> = Rgb([20, 200, 20]);
const BLUE: Rgb<u8> = Rgb([20, 20, 220]);

struct Client {
    app: TestApp,
    token: String,
}

impl Client {
    async fn new(model: Option<Arc<FakeModel>>) -> Self {
        let app = TestApp::new().restarted(model);
        let credentials = json!({ "email": "ada@example.com", "password": "correct horse" });
        app.post("/api/users", credentials.clone()).await;
        let (_, body) = app.post("/api/login", credentials).await;
        let token = body["data"]["token"].as_str().unwrap().to_string();
        Self { app, token }
    }

    fn restarted(self, model: Option<Arc<FakeModel>>) -> Self {
        Self {
            app: self.app.restarted(model),
            token: self.token,
        }
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn upload(&self, path: &str, photo: Vec<u8>) -> (StatusCode, Value) {
        let token = Some(self.token.as_str());
        let (status, _, body) = self
            .app
            .send_raw(Method::POST, path, token, "image/jpeg", Body::from(photo))
            .await;
        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn group_photo(&self, photo: Vec<u8>) -> i64 {
        let (status, body) = self.upload(SEVERAL, photo).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["data"]["kind"], "group_photo");
        body["data"]["id"].as_i64().unwrap()
    }

    async fn draft(&self) -> i64 {
        let (status, body) = self.upload(DRAFTS, table().png()).await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["id"].as_i64().unwrap()
    }

    async fn list(&self, path: &str) -> Vec<Value> {
        let (status, body) = self.send(Method::GET, path, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].as_array().unwrap().clone()
    }

    async fn states(&self, path: &str) -> Vec<Value> {
        let listed = self.list(path).await;
        listed.iter().map(|entry| entry["state"].clone()).collect()
    }

    async fn photo(&self, path: &str) -> (StatusCode, String, Vec<u8>) {
        let path = format!("{path}/photo");
        let (status, headers, bytes) = self
            .app
            .send_raw(
                Method::GET,
                &path,
                Some(&self.token),
                "application/json",
                Body::empty(),
            )
            .await;
        let media_type = headers[header::CONTENT_TYPE].to_str().unwrap().to_string();
        (status, media_type, bytes)
    }

    /// The pictures of the drafts in the inbox, oldest draft first.
    async fn crops(&self) -> Vec<RgbImage> {
        let mut crops = Vec::new();
        for draft in self.list(DRAFTS).await {
            let (status, media_type, bytes) =
                self.photo(&format!("{DRAFTS}/{}", draft["id"])).await;
            assert_eq!(
                (status, media_type.as_str()),
                (StatusCode::OK, "image/jpeg")
            );
            crops.push(read(&bytes));
        }
        crops
    }

    async fn discard(&self, id: i64) -> StatusCode {
        let path = format!("{GROUP_PHOTOS}/{id}");
        self.send(Method::DELETE, &path, json!({})).await.0
    }

    async fn retry(&self, id: i64) -> StatusCode {
        let path = format!("{GROUP_PHOTOS}/{id}/retry");
        self.send(Method::POST, &path, json!({})).await.0
    }

    /// Lets every automatic attempt at the waiting drafts and group photos go by.
    async fn use_up_attempts(&self) {
        for _ in 0..12 {
            while self.app.process_next_draft().await {}
            tokio::time::advance(60 * MINUTE).await;
        }
    }

    async fn process(&self) {
        assert!(self.app.process_next_draft().await);
    }

    /// Runs `meanwhile` once the model is looking for things, then lets it reply.
    async fn while_splitting(
        &self,
        model: &FakeModel,
        found: Vec<ThingBox>,
        meanwhile: impl Future<Output = ()>,
    ) {
        tokio::join!(self.process(), async {
            until_searched(model, model.searched().len() + 1).await;
            meanwhile.await;
            model.find(Ok(found));
        });
    }
}

async fn until_searched(model: &FakeModel, times: usize) {
    while model.searched().len() < times {
        // Reading the photo happens on another thread.
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

trait Scene {
    fn with(self, color: Rgb<u8>, area: [u32; 4]) -> Self;
    fn png(&self) -> Vec<u8>;
}

fn table() -> RgbImage {
    RgbImage::from_pixel(400, 200, TABLE)
}

impl Scene for RgbImage {
    fn with(mut self, color: Rgb<u8>, [left, top, right, bottom]: [u32; 4]) -> Self {
        for x in left..right {
            for y in top..bottom {
                self.put_pixel(x, y, color);
            }
        }
        self
    }

    fn png(&self) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        self.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }
}

/// A JPEG whose tag says how to turn it to be the right way up.
fn jpeg_with_orientation(image: &RgbImage, orientation: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 95);
    let exif = [
        b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".as_slice(),
        &[orientation, 0, 0, 0, 0, 0, 0, 0],
    ];
    encoder.set_exif_metadata(exif.concat()).unwrap();
    encoder
        .write_image(
            image,
            image.width(),
            image.height(),
            ExtendedColorType::Rgb8,
        )
        .unwrap();
    bytes
}

fn read(bytes: &[u8]) -> RgbImage {
    image::load_from_memory(bytes).unwrap().into_rgb8()
}

fn thing(left: f64, top: f64, right: f64, bottom: f64) -> ThingBox {
    ThingBox::new(left, top, right, bottom).unwrap()
}

/// JPEG changes colours slightly.
fn looks(actual: Rgb<u8>, expected: Rgb<u8>) -> bool {
    let channels = actual.0.into_iter().zip(expected.0);
    channels.into_iter().all(|(a, b)| a.abs_diff(b) < 40)
}

fn assert_shows(photo: &RgbImage, x: u32, y: u32, color: Rgb<u8>) {
    let actual = *photo.get_pixel(x, y);
    assert!(
        looks(actual, color),
        "{actual:?} at {x}, {y} is not {color:?}"
    );
}

fn switched_off() -> DetailSuggestionError {
    DetailSuggestionError::Unreachable("10.0.0.5 did not answer".into())
}

fn no_boxes() -> DetailSuggestionError {
    DetailSuggestionError::InvalidReply("a box".into())
}

fn toolbox() -> SuggestedDetails {
    SuggestedDetails::new("Toolbox", "Red steel toolbox", &["Storage"], true)
}

#[tokio::test]
async fn a_group_photo_is_replaced_by_a_draft_for_each_thing_showing_only_that_thing() {
    let model = FakeModel::replying(Ok(toolbox()));
    let client = Client::new(Some(model.clone())).await;
    let photo = table()
        .with(RED, [40, 40, 140, 160])
        .with(BLUE, [240, 80, 320, 120])
        .png();

    let id = client.group_photo(photo.clone()).await;

    let listed = client.list(GROUP_PHOTOS).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["added_by"], "ada@example.com");
    assert_eq!(listed[0]["state"], "waiting");
    let picture = client.photo(&format!("{GROUP_PHOTOS}/{id}")).await;
    assert_eq!(picture, (StatusCode::OK, "image/png".into(), photo));
    assert!(client.list(DRAFTS).await.is_empty());

    let found = vec![thing(0.1, 0.2, 0.35, 0.8), thing(0.6, 0.4, 0.8, 0.6)];
    client
        .while_splitting(&model, found, async {
            assert_eq!(client.states(GROUP_PHOTOS).await, ["processing"]);
        })
        .await;

    assert!(client.list(GROUP_PHOTOS).await.is_empty());
    assert_eq!(client.states(DRAFTS).await, ["waiting", "waiting"]);
    let crops = client.crops().await;
    // Each box of 100 x 120 and 80 x 40 pixels gets 5% more on every side.
    assert_eq!(crops[0].dimensions(), (110, 132));
    assert_shows(&crops[0], 1, 1, TABLE);
    assert_shows(&crops[0], 55, 66, RED);
    assert_shows(&crops[0], 108, 130, TABLE);
    assert_eq!(crops[1].dimensions(), (88, 44));
    assert_shows(&crops[1], 44, 22, BLUE);
    assert!(!crops[0].pixels().any(|pixel| looks(*pixel, BLUE)));
    assert!(!crops[1].pixels().any(|pixel| looks(*pixel, RED)));

    client.process().await;
    let drafts = client.list(DRAFTS).await;
    assert_eq!(drafts[0]["name"], "Toolbox");
    assert_eq!(drafts[1]["state"], "waiting");
    let SuggestionSource::Photo(shown) = &model.asked()[0].0 else {
        panic!("the model was not shown a photo");
    };
    assert_eq!(read(shown.bytes()), crops[0]);
}

#[tokio::test]
async fn a_photo_taken_sideways_is_shown_to_the_model_and_cut_out_the_right_way_up() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    // Seen upright, the thing is red above green.
    let upright = table()
        .with(RED, [40, 40, 140, 100])
        .with(GREEN, [40, 100, 140, 160]);
    let sideways = image::imageops::rotate270(&upright);
    client
        .group_photo(jpeg_with_orientation(&sideways, 6))
        .await;

    model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
    client.process().await;

    let shown = read(model.searched()[0].bytes());
    assert_eq!(shown.dimensions(), (400, 200));
    assert_shows(&shown, 90, 60, RED);
    assert_shows(&shown, 90, 140, GREEN);
    let crops = client.crops().await;
    assert_eq!(crops.len(), 1);
    assert_eq!(crops[0].dimensions(), (110, 132));
    assert_shows(&crops[0], 55, 30, RED);
    assert_shows(&crops[0], 55, 100, GREEN);
}

#[tokio::test]
async fn a_crop_stays_inside_the_photo() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    client.group_photo(table().png()).await;

    model.find(Ok(vec![
        thing(0.0, 0.0, 0.5, 0.5),
        thing(0.5, 0.5, 1.0, 1.0),
        thing(0.0, 0.0, 1.0, 1.0),
        thing(0.9999, 0.9999, 1.0, 1.0),
    ]));
    client.process().await;

    let sizes: Vec<_> = client
        .crops()
        .await
        .iter()
        .map(|c| c.dimensions())
        .collect();
    assert_eq!(sizes, [(210, 105), (210, 105), (400, 200), (1, 1)]);
}

#[tokio::test]
async fn clear_areas_of_a_photo_become_white() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 0]))
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    client.group_photo(bytes.into_inner()).await;

    model.find(Ok(vec![thing(0.2, 0.2, 0.8, 0.8)]));
    client.process().await;

    assert_shows(&client.crops().await[0], 30, 30, Rgb([255, 255, 255]));
}

#[tokio::test]
async fn the_drafts_keep_the_author_and_location_and_become_assets_with_their_own_picture() {
    let model = FakeModel::never_replying();
    let mut client = Client::new(Some(model.clone())).await;
    let assets = "/api/tenants/1/assets";
    let drawer = json!({ "name": "Drawer", "is_container": true });
    let (_, drawer) = client.send(Method::POST, assets, drawer).await;
    let drawer = &drawer["data"]["id"];
    let photo = table().with(RED, [40, 40, 140, 160]).png();
    let path = format!("{SEVERAL}&location_id={drawer}");
    let (status, added) = client.upload(&path, photo).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(added["data"]["location_id"], *drawer);
    let grace = json!({ "email": "grace@example.com", "password": "correct horse" });
    client.app.post("/api/users", grace.clone()).await;
    let (_, body) = client.app.post("/api/login", grace).await;
    client.token = body["data"]["token"].as_str().unwrap().to_string();

    model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
    client.process().await;

    let drafts = client.list(DRAFTS).await;
    assert_eq!(drafts[0]["added_by"], "ada@example.com");
    assert_eq!(drafts[0]["location_id"], *drawer);
    assert_eq!(drafts[0]["edited_fields"], json!(["location"]));
    let path = format!("{DRAFTS}/{}", drafts[0]["id"]);
    let crop = client.photo(&path).await;
    let name = json!({ "name": "Spanner" });
    client.send(Method::PATCH, &path, name).await;
    let (status, asset) = client
        .send(Method::POST, &format!("{path}/approve"), json!({}))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(asset["data"]["parent_id"], *drawer);
    let path = format!("{assets}/{}", asset["data"]["id"]);
    assert_eq!(client.photo(&path).await, crop);
}

#[tokio::test]
async fn an_unusable_location_is_refused_without_adding_a_group_photo() {
    let client = Client::new(Some(FakeModel::never_replying())).await;

    let path = format!("{SEVERAL}&location_id=999");
    let (status, body) = client.upload(&path, table().png()).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    let message = "location not found; choose another container";
    assert_eq!(body["error"]["message"], message);
    assert!(client.list(GROUP_PHOTOS).await.is_empty());
}

#[tokio::test]
async fn a_photo_in_which_nothing_is_found_becomes_one_ordinary_draft() {
    let model = FakeModel::replying(Ok(toolbox()));
    let client = Client::new(Some(model.clone())).await;
    let photo = table().png();
    client.group_photo(photo.clone()).await;

    model.find(Ok(vec![]));
    client.process().await;

    assert!(client.list(GROUP_PHOTOS).await.is_empty());
    let drafts = client.list(DRAFTS).await;
    assert_eq!(client.states(DRAFTS).await, ["waiting"]);
    assert_eq!(drafts[0]["edited_fields"], json!([]));
    let path = format!("{DRAFTS}/{}", drafts[0]["id"]);
    assert_eq!(client.photo(&path).await.2, photo);
    client.process().await;
    assert_eq!(client.list(DRAFTS).await[0]["name"], "Toolbox");
}

#[tokio::test]
async fn at_most_thirty_drafts_are_made_from_one_photo() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    client.group_photo(table().png()).await;

    let column = |n: u32| f64::from(n) / 40.0;
    let things = (0..40).map(|n| thing(column(n), 0.0, column(n + 1), 1.0));
    model.find(Ok(things.collect()));
    client.process().await;

    assert_eq!(client.list(DRAFTS).await.len(), 30);
}

/// A photo that claims to be 65,000 pixels on each side.
fn enormous() -> Vec<u8> {
    let mut photo = jpeg_with_orientation(&table(), 6);
    let size = photo
        .windows(4)
        .position(|bytes| bytes == [0, 200, 1, 144])
        .unwrap();
    photo[size..size + 4].copy_from_slice(&[0xFD, 0xE8, 0xFD, 0xE8]);
    photo
}

#[tokio::test]
async fn a_photo_that_cannot_be_split_becomes_one_ordinary_draft() {
    let mut cut_short = table().png();
    cut_short.truncate(60);
    for photo in [enormous(), b"\xFF\xD8\xFF\xE0 a drawer".to_vec(), cut_short] {
        let model = FakeModel::never_replying();
        model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
        let client = Client::new(Some(model)).await;
        client.group_photo(photo.clone()).await;

        client.process().await;

        assert!(client.list(GROUP_PHOTOS).await.is_empty());
        let drafts = client.list(DRAFTS).await;
        assert_eq!(client.states(DRAFTS).await, ["waiting"]);
        let path = format!("{DRAFTS}/{}", drafts[0]["id"]);
        assert_eq!(client.photo(&path).await.2, photo);
    }
}

#[tokio::test(start_paused = true)]
async fn an_unusable_reply_is_a_failed_attempt_that_keeps_the_group_photo() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let id = client.group_photo(table().png()).await;
    model.find(Err(no_boxes()));

    for minutes in [1, 5, 15, 60, 240] {
        client.process().await;
        let waiting = &client.list(GROUP_PHOTOS).await[0];
        assert_eq!(waiting["state"], "waiting");
        assert_eq!(waiting["retrying"], true);
        tokio::time::advance(minutes * MINUTE - Duration::from_secs(1)).await;
        assert!(!client.app.process_next_draft().await);
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    client.process().await;

    let failed = &client.list(GROUP_PHOTOS).await[0];
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["retrying"], false);
    assert!(client.list(DRAFTS).await.is_empty());
    assert_eq!(client.discard(id).await, StatusCode::NO_CONTENT);
}

#[tokio::test(start_paused = true)]
async fn group_photos_wait_as_long_as_it_takes_for_the_model_to_be_usable() {
    let wrong_key = DetailSuggestionError::Refused("it answered 401 for key sk-1".into());
    for (error, problem) in [(switched_off(), "unreachable"), (wrong_key, "refused")] {
        let model = FakeModel::replying(Ok(toolbox()));
        model.find(Err(error));
        let client = Client::new(Some(model.clone())).await;
        client.group_photo(table().png()).await;
        let worker = tokio::spawn(client.app.run_worker());

        tokio::time::sleep(24 * 60 * MINUTE).await;

        let waiting = &client.list(GROUP_PHOTOS).await[0];
        assert_eq!(waiting["state"], "waiting");
        assert_eq!(waiting["retrying"], false);
        assert_eq!(waiting["model_problem"], problem);
        assert!(!waiting.to_string().contains("sk-1"));
        assert!(!waiting.to_string().contains("10.0.0.5"));
        assert!(client.list(DRAFTS).await.is_empty());

        model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
        tokio::time::sleep(MINUTE).await;

        assert!(client.list(GROUP_PHOTOS).await.is_empty());
        assert_eq!(client.states(DRAFTS).await, ["ready"]);
        client.app.stop_worker();
        worker.await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_model_that_is_down_does_not_use_up_attempts_a_group_photo_has_left() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    client.group_photo(table().png()).await;
    model.find(Err(no_boxes()));
    client.process().await;
    tokio::time::advance(MINUTE).await;

    model.find(Err(switched_off()));
    for _ in 0..10 {
        client.process().await;
    }
    model.find(Err(no_boxes()));
    client.use_up_attempts().await;

    assert_eq!(client.states(GROUP_PHOTOS).await, ["failed"]);
    assert_eq!(model.searched().len(), 6 + 10);
}

#[tokio::test]
async fn without_a_model_a_photo_of_several_things_is_an_ordinary_draft_at_once() {
    let client = Client::new(None).await;

    let (status, body) = client.upload(SEVERAL, table().png()).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["data"]["kind"], "draft");
    assert_eq!(body["data"]["state"], "ready");
    assert_eq!(client.states(DRAFTS).await, ["ready"]);
    assert!(client.list(GROUP_PHOTOS).await.is_empty());
}

#[tokio::test]
async fn a_group_photo_left_waiting_becomes_a_ready_draft_once_the_host_removes_the_model() {
    let client = Client::new(Some(FakeModel::never_replying())).await;
    client.group_photo(table().png()).await;
    let client = client.restarted(None);

    client.process().await;

    assert!(client.list(GROUP_PHOTOS).await.is_empty());
    let drafts = client.list(DRAFTS).await;
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0]["state"], "ready");
    assert_eq!(drafts[0]["name"], Value::Null);
}

#[tokio::test]
async fn a_group_photo_can_be_discarded_while_waiting_or_being_split() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let waiting = client.group_photo(table().png()).await;
    assert_eq!(client.discard(waiting).await, StatusCode::NO_CONTENT);
    assert!(!client.app.process_next_draft().await);
    let path = format!("{GROUP_PHOTOS}/{waiting}");
    assert_eq!(client.photo(&path).await.0, StatusCode::NOT_FOUND);

    let splitting = client.group_photo(table().png()).await;
    let found = vec![thing(0.1, 0.2, 0.35, 0.8)];
    client
        .while_splitting(&model, found, async {
            assert_eq!(client.discard(splitting).await, StatusCode::NO_CONTENT);
        })
        .await;

    assert!(client.list(GROUP_PHOTOS).await.is_empty());
    assert!(client.list(DRAFTS).await.is_empty());
    let path = format!("{GROUP_PHOTOS}/{splitting}");
    let (status, body) = client.send(Method::DELETE, &path, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let message = "group photo not found; it may have been split or discarded";
    assert_eq!(body["error"]["message"], message);
}

#[tokio::test]
async fn group_photos_need_permission_to_edit_assets() {
    let client = Client::new(Some(FakeModel::never_replying())).await;
    let id = client.group_photo(table().png()).await;
    client.app.store.deny(PermissionSlug::AssetsWrite);

    let one = format!("{GROUP_PHOTOS}/{id}");
    for (method, path) in [
        (Method::POST, SEVERAL),
        (Method::GET, GROUP_PHOTOS),
        (Method::GET, &format!("{one}/photo")),
        (Method::POST, &format!("{one}/retry")),
        (Method::DELETE, &one),
    ] {
        let (status, _) = client.send(method, path, json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn a_group_photo_cannot_be_reached_through_another_workspace() {
    let client = Client::new(Some(FakeModel::never_replying())).await;
    let id = client.group_photo(table().png()).await;

    let elsewhere = "/api/tenants/2/group-photos";
    assert!(client.list(elsewhere).await.is_empty());
    let one = format!("{elsewhere}/{id}");
    for (method, path) in [
        (Method::GET, &format!("{one}/photo")),
        (Method::POST, &format!("{one}/retry")),
        (Method::DELETE, &one),
    ] {
        let (status, _) = client.send(method, path, json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(client.list(GROUP_PHOTOS).await.len(), 1);
}

#[tokio::test]
async fn group_photos_stay_out_of_drafts_asset_lists_search_and_location_suggestions() {
    let client = Client::new(Some(FakeModel::never_replying())).await;
    let assets = "/api/tenants/1/assets";
    let drawer = json!({ "name": "Drawer", "is_container": true });
    let (_, drawer) = client.send(Method::POST, assets, drawer).await;
    let path = format!("{SEVERAL}&location_id={}", drawer["data"]["id"]);
    client.upload(&path, table().png()).await;

    assert!(client.list(DRAFTS).await.is_empty());
    assert_eq!(client.list(assets).await.len(), 1);
    let search = json!({ "text": "photo" });
    let (_, found) = client
        .send(Method::POST, &format!("{assets}/search"), search)
        .await;
    assert_eq!(found["data"], json!([]));
    let typed = json!({ "name": "Spanner", "description": "", "tags": [] });
    let suggestions = "/api/tenants/1/locations/suggestions";
    let (_, suggested) = client.send(Method::POST, suggestions, typed).await;
    assert_eq!(suggested["data"], json!([]));
}

#[tokio::test]
async fn uploads_that_do_not_ask_for_several_things_are_drafts_as_before() {
    let client = Client::new(Some(FakeModel::never_replying())).await;

    for path in [DRAFTS, &format!("{DRAFTS}?several_things=false")] {
        let (status, body) = client.upload(path, table().png()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["data"].get("kind"), None);
        assert_eq!(body["data"]["state"], "waiting");
    }

    assert_eq!(client.list(DRAFTS).await.len(), 2);
    assert!(client.list(GROUP_PHOTOS).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn whatever_has_been_due_longest_goes_first_whether_draft_or_group_photo() {
    let model = FakeModel::replying(Ok(toolbox()));
    model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
    let client = Client::new(Some(model.clone())).await;
    for turn in ["draft", "group photo", "draft", "group photo"] {
        match turn {
            "draft" => client.draft().await,
            _ => client.group_photo(table().png()).await,
        };
        tokio::time::advance(Duration::from_secs(1)).await;
    }

    let mut worked_on = Vec::new();
    for _ in 0..6 {
        let searched = model.searched().len();
        client.process().await;
        worked_on.push(if model.searched().len() > searched {
            "group photo"
        } else {
            "draft"
        });
    }

    // The last two are the drafts that the group photos were split into.
    let expected = [
        "draft",
        "group photo",
        "draft",
        "group photo",
        "draft",
        "draft",
    ];
    assert_eq!(worked_on, expected);
    assert!(!client.app.process_next_draft().await);
}

#[tokio::test(start_paused = true)]
async fn a_group_photo_left_processing_by_a_crash_is_split_once_by_the_next_server() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    client.group_photo(table().png()).await;
    tokio::select! {
        _ = client.app.process_next_draft() => panic!("the group photo was split"),
        () = until_searched(&model, 1) => {}
    }
    assert_eq!(client.states(GROUP_PHOTOS).await, ["processing"]);

    tokio::time::advance(MINUTE).await;
    client.process().await;
    assert_eq!(client.states(GROUP_PHOTOS).await, ["waiting"]);
    tokio::time::advance(MINUTE).await;
    model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
    client.process().await;

    assert!(client.list(GROUP_PHOTOS).await.is_empty());
    assert_eq!(client.states(DRAFTS).await, ["waiting"]);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_lost_its_group_photo_adds_no_drafts() {
    let frozen_model = FakeModel::never_replying();
    let client = Client::new(Some(frozen_model.clone())).await;
    client.group_photo(table().png()).await;
    let model = FakeModel::never_replying();
    let other_server = client.app.restarted(Some(model.clone()));
    let mut frozen = Box::pin(client.app.process_next_draft());
    tokio::select! {
        _ = &mut frozen => panic!("the group photo was split"),
        () = until_searched(&frozen_model, 1) => {}
    }

    tokio::time::advance(MINUTE).await;
    assert!(other_server.process_next_draft().await);
    tokio::time::advance(MINUTE).await;
    let (newer, ()) = tokio::join!(other_server.process_next_draft(), async {
        until_searched(&model, 1).await;
        let late = [thing(0.0, 0.0, 0.5, 1.0), thing(0.5, 0.0, 1.0, 1.0)];
        frozen_model.find(Ok(late.to_vec()));
        assert!(frozen.await);
        assert_eq!(client.states(GROUP_PHOTOS).await, ["processing"]);
        assert!(client.list(DRAFTS).await.is_empty());
        model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
    });

    assert!(newer);
    assert!(client.list(GROUP_PHOTOS).await.is_empty());
    assert_eq!(client.states(DRAFTS).await, ["waiting"]);
}

#[tokio::test]
async fn shutting_down_puts_a_group_photo_back_in_the_queue_without_counting_the_attempt() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    client.group_photo(table().png()).await;

    tokio::join!(client.app.process_next_draft(), async {
        until_searched(&model, 1).await;
        client.app.stop_worker();
    });

    let waiting = &client.list(GROUP_PHOTOS).await[0];
    assert_eq!(waiting["state"], "waiting");
    assert_eq!(waiting["retrying"], false);
}

#[tokio::test(start_paused = true)]
async fn retrying_a_failed_group_photo_puts_it_back_in_the_queue_with_all_its_attempts() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let id = client.group_photo(table().png()).await;
    model.find(Err(no_boxes()));
    client.use_up_attempts().await;
    assert_eq!(client.states(GROUP_PHOTOS).await, ["failed"]);

    for _ in 0..2 {
        assert_eq!(client.retry(id).await, StatusCode::NO_CONTENT);
        let waiting = &client.list(GROUP_PHOTOS).await[0];
        assert_eq!(waiting["state"], "waiting");
        assert_eq!(waiting["retrying"], false);
    }

    client.process().await;
    assert_eq!(client.list(GROUP_PHOTOS).await[0]["retrying"], true);
    model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
    tokio::time::advance(MINUTE).await;
    client.process().await;
    assert_eq!(client.states(DRAFTS).await, ["waiting"]);
    assert_eq!(client.retry(id).await, StatusCode::NOT_FOUND);
}

#[tokio::test(start_paused = true)]
async fn every_failed_draft_and_group_photo_in_a_workspace_can_be_retried_at_once() {
    let model = FakeModel::replying(Err(no_boxes()));
    model.find(Err(no_boxes()));
    let client = Client::new(Some(model.clone())).await;
    client.draft().await;
    for _ in 0..2 {
        client.group_photo(table().png()).await;
    }
    let elsewhere = "/api/tenants/2/drafts?several_things=true";
    client.upload(elsewhere, table().png()).await;
    client.use_up_attempts().await;
    assert_eq!(client.states(DRAFTS).await, ["failed"]);
    assert_eq!(client.states(GROUP_PHOTOS).await, ["failed", "failed"]);

    let path = format!("{DRAFTS}/retry");
    let (status, _) = client.send(Method::POST, &path, json!({})).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(client.states(DRAFTS).await, ["waiting"]);
    assert_eq!(client.states(GROUP_PHOTOS).await, ["waiting", "waiting"]);
    model.reply(Ok(toolbox()));
    model.find(Ok(vec![thing(0.1, 0.2, 0.35, 0.8)]));
    while client.app.process_next_draft().await {}
    assert_eq!(client.states(DRAFTS).await, ["ready"; 3]);
    assert!(client.list(GROUP_PHOTOS).await.is_empty());
    let elsewhere = "/api/tenants/2/group-photos";
    assert_eq!(client.states(elsewhere).await, ["failed"]);
}
