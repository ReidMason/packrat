mod support;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use packrat_application::{DetailSuggestionError, SuggestedDetails, SuggestionSource};
use packrat_domain::photo::Photo;
use serde_json::{Value, json};
use support::{FakeModel, TestApp};

const DRAFTS: &str = "/api/tenants/1/drafts";
const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0 a spanner";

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

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.app.send(method, path, Some(&self.token), body).await
    }

    async fn upload_to(&self, tenant_id: i64) -> Value {
        let path = format!("/api/tenants/{tenant_id}/drafts");
        let token = Some(self.token.as_str());
        let (status, _, body) = self
            .app
            .send_raw(Method::POST, &path, token, "image/jpeg", Body::from(JPEG))
            .await;
        assert_eq!(status, StatusCode::CREATED);
        serde_json::from_slice::<Value>(&body).unwrap()["data"].clone()
    }

    async fn draft(&self) -> i64 {
        self.upload_to(1).await["id"].as_i64().unwrap()
    }

    async fn get(&self, draft: i64) -> Value {
        let path = format!("{DRAFTS}/{draft}");
        let (status, body) = self.send(Method::GET, &path, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        body["data"].clone()
    }

    async fn edit(&self, draft: i64, changes: Value) {
        let path = format!("{DRAFTS}/{draft}");
        let (status, _) = self.send(Method::PATCH, &path, changes).await;
        assert_eq!(status, StatusCode::OK);
    }

    async fn approve(&self, draft: i64) -> Value {
        let path = format!("{DRAFTS}/{draft}/approve");
        let (status, body) = self.send(Method::POST, &path, json!({})).await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"].clone()
    }

    async fn discard(&self, draft: i64) {
        let path = format!("{DRAFTS}/{draft}");
        let (status, _) = self.send(Method::DELETE, &path, json!({})).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    async fn retry(&self, draft: i64) -> StatusCode {
        let path = format!("{DRAFTS}/{draft}/retry");
        self.send(Method::POST, &path, json!({})).await.0
    }

    async fn states(&self) -> Vec<Value> {
        let (_, body) = self.send(Method::GET, DRAFTS, json!({})).await;
        let drafts = body["data"].as_array().unwrap();
        drafts.iter().map(|d| d["state"].clone()).collect()
    }

    async fn add_tag(&self, tenant_id: i64, name: &str) {
        let path = format!("/api/tenants/{tenant_id}/tags");
        let (status, _) = self
            .send(Method::POST, &path, json!({ "name": name }))
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    async fn workspace_tags(&self) -> Vec<Value> {
        let path = "/api/tenants/1/tags/search";
        let (_, body) = self.send(Method::POST, path, json!({})).await;
        let tags = body["data"].as_array().unwrap();
        let mut names: Vec<_> = tags.iter().map(|tag| tag["name"].clone()).collect();
        names.sort_by_key(Value::to_string);
        names
    }
}

fn toolbox() -> SuggestedDetails {
    SuggestedDetails::new("Toolbox", "Red steel toolbox", &["Storage"], true)
}

/// Runs `meanwhile` once the model has been asked, then lets it reply.
async fn while_processing(
    client: &Client,
    model: &FakeModel,
    reply: SuggestedDetails,
    meanwhile: impl Future<Output = ()>,
) {
    let asked = model.asked().len();
    let (processed, ()) = tokio::join!(client.app.process_next_draft(), async {
        while model.asked().len() == asked {
            tokio::task::yield_now().await;
        }
        meanwhile.await;
        model.reply(Ok(reply));
    });
    assert!(processed);
}

#[tokio::test]
async fn the_model_fills_in_a_waiting_draft_from_its_photo() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;

    let uploaded = client.upload_to(1).await;
    assert_eq!(uploaded["state"], "waiting");
    let id = uploaded["id"].as_i64().unwrap();
    while_processing(&client, &model, toolbox(), async {
        assert_eq!(client.get(id).await["state"], "processing");
    })
    .await;

    let filled = client.get(id).await;
    assert_eq!(filled["state"], "ready");
    assert_eq!(filled["name"], "Toolbox");
    assert_eq!(filled["description"], "Red steel toolbox");
    assert_eq!(filled["tags"], json!(["Storage"]));
    assert_eq!(filled["is_container"], true);
    assert_eq!(filled["location_id"], Value::Null);
    assert_eq!(filled["edited_fields"], json!([]));
    let photo = Photo::parse(JPEG.to_vec()).unwrap();
    assert_eq!(model.asked(), [(SuggestionSource::Photo(photo), vec![])]);
    assert!(!client.app.process_next_draft().await);
}

#[tokio::test]
async fn drafts_are_processed_one_at_a_time_oldest_first() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    client.draft().await;
    client.draft().await;
    assert_eq!(client.states().await, ["waiting", "waiting"]);

    while_processing(&client, &model, toolbox(), async {
        assert_eq!(client.states().await, ["processing", "waiting"]);
        assert!(!client.app.process_next_draft().await);
    })
    .await;

    assert_eq!(client.states().await, ["ready", "waiting"]);
    assert!(client.app.process_next_draft().await);
    assert_eq!(client.states().await, ["ready", "ready"]);
}

#[tokio::test]
async fn results_leave_alone_what_a_person_edited_before_or_during_processing() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;
    client.edit(id, json!({ "description": null })).await;

    while_processing(&client, &model, toolbox(), async {
        client.edit(id, json!({ "name": "Tackle box" })).await;
        client.edit(id, json!({ "is_container": false })).await;
    })
    .await;

    let draft = client.get(id).await;
    assert_eq!(draft["state"], "ready");
    assert_eq!(draft["name"], "Tackle box");
    assert_eq!(draft["description"], Value::Null);
    assert_eq!(draft["is_container"], false);
    assert_eq!(draft["tags"], json!(["Storage"]));
    assert_eq!(
        draft["edited_fields"],
        json!(["name", "description", "is_container"])
    );
}

#[tokio::test]
async fn a_result_for_a_draft_that_was_handled_meanwhile_is_ignored() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let (approved, discarded) = (client.draft().await, client.draft().await);
    let last = client.draft().await;

    client.edit(approved, json!({ "name": "Spanner" })).await;
    while_processing(&client, &model, toolbox(), async {
        client.approve(approved).await;
    })
    .await;
    let model = FakeModel::never_replying();
    let client = Client {
        app: client.app.restarted(Some(model.clone())),
        token: client.token,
    };
    while_processing(&client, &model, toolbox(), async {
        client.discard(discarded).await;
    })
    .await;

    assert_eq!(client.states().await, ["waiting"]);
    let path = "/api/tenants/1/assets";
    let (_, assets) = client.send(Method::GET, path, json!({})).await;
    assert_eq!(assets["data"].as_array().unwrap().len(), 1);
    assert_eq!(assets["data"][0]["name"], "Spanner");
    assert_eq!(assets["data"][0]["description"], Value::Null);
    assert!(client.app.process_next_draft().await);
    assert_eq!(client.get(last).await["state"], "ready");
}

#[tokio::test]
async fn waiting_drafts_can_be_approved_or_discarded() {
    let model = FakeModel::replying(Ok(toolbox()));
    let client = Client::new(Some(model.clone())).await;
    let (approved, discarded) = (client.draft().await, client.draft().await);

    client.edit(approved, json!({ "name": "Spanner" })).await;
    client.approve(approved).await;
    client.discard(discarded).await;

    assert!(!client.app.process_next_draft().await);
    assert!(model.asked().is_empty());
}

#[tokio::test]
async fn the_model_is_offered_the_tags_of_the_workspace_and_its_other_drafts() {
    let model = FakeModel::replying(Ok(SuggestedDetails::new(
        "Spanner",
        "",
        &["hand tool", "TOOL"],
        false,
    )));
    let client = Client::new(Some(model.clone())).await;
    client.add_tag(1, "Tool").await;
    client.add_tag(2, "Foreign tag").await;
    let foreign = client.upload_to(2).await["id"].as_i64().unwrap();
    let path = format!("/api/tenants/2/drafts/{foreign}");
    let changes = json!({ "tags": ["Foreign proposal"] });
    client.send(Method::PATCH, &path, changes).await;
    assert!(client.app.process_next_draft().await);
    let other = client.draft().await;
    let proposed = json!({ "tags": ["Hand Tool", "tool"] });
    client.edit(other, proposed).await;
    assert!(client.app.process_next_draft().await);
    let id = client.draft().await;

    assert!(client.app.process_next_draft().await);

    let offered = &model.asked()[2].1;
    assert_eq!(offered, &["Tool", "Hand Tool"]);
    assert_eq!(client.get(id).await["tags"], json!(["Hand Tool", "Tool"]));
    assert_eq!(client.workspace_tags().await, ["Tool"]);

    client.approve(id).await;
    assert_eq!(client.workspace_tags().await, ["Hand Tool", "Tool"]);
}

#[tokio::test]
async fn tags_proposed_by_drafts_are_offered_even_in_a_workspace_with_very_many_tags() {
    let model = FakeModel::replying(Ok(toolbox()));
    let client = Client::new(Some(model.clone())).await;
    for n in 0..310 {
        client.add_tag(1, &format!("Tag {n:03}")).await;
    }
    let other = client.draft().await;
    client.edit(other, json!({ "tags": ["Camping"] })).await;
    assert!(client.app.process_next_draft().await);
    client.draft().await;

    assert!(client.app.process_next_draft().await);

    let alone = &model.asked()[0].1;
    assert_eq!(alone.len(), 300);
    let offered = &model.asked()[1].1;
    assert_eq!(offered.len(), 300);
    assert_eq!(offered[0], "Tag 000");
    assert_eq!(offered[299], "Camping");
}

#[tokio::test]
async fn a_full_inbox_does_not_crowd_out_the_tags_of_the_workspace() {
    let model = FakeModel::replying(Ok(toolbox()));
    let client = Client::new(Some(model.clone())).await;
    for n in 0..310 {
        client.add_tag(1, &format!("Tag {n:03}")).await;
    }
    let other = client.draft().await;
    let proposed: Vec<String> = (0..200).map(|n| format!("Proposal {n}")).collect();
    client.edit(other, json!({ "tags": proposed })).await;
    assert!(client.app.process_next_draft().await);
    client.draft().await;

    assert!(client.app.process_next_draft().await);

    let offered = &model.asked()[1].1;
    let existing = offered.iter().filter(|tag| tag.starts_with("Tag"));
    assert_eq!((existing.count(), offered.len()), (250, 300));
}

#[tokio::test]
async fn suggest_also_prefers_tags_proposed_by_drafts_in_the_workspace() {
    let model = FakeModel::replying(Ok(toolbox()));
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;
    client.edit(id, json!({ "tags": ["storage"] })).await;
    let foreign = client.upload_to(2).await["id"].as_i64().unwrap();
    let path = format!("/api/tenants/2/drafts/{foreign}");
    let changes = json!({ "tags": ["Foreign proposal"] });
    client.send(Method::PATCH, &path, changes).await;
    let typed = json!({ "name": "toolbox" });
    let path = "/api/tenants/1/assets";
    let (_, asset) = client.send(Method::POST, path, typed.clone()).await;
    let for_asset = format!("{path}/{}/suggestions", asset["data"]["id"]);

    for path in ["/api/tenants/1/suggestions", &for_asset] {
        let (status, body) = client.send(Method::POST, path, typed.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["tags"], json!(["storage"]));
    }
    assert!(model.asked().iter().all(|(_, tags)| tags == &["storage"]));
    assert_eq!(model.asked().len(), 2);
}

#[tokio::test]
async fn without_a_model_drafts_are_ready_at_once_with_blank_details() {
    let client = Client::new(None).await;

    let uploaded = client.upload_to(1).await;

    assert_eq!(uploaded["state"], "ready");
    assert_eq!(uploaded["name"], Value::Null);
    assert_eq!(uploaded["tags"], json!([]));
    assert!(!client.app.process_next_draft().await);
}

#[tokio::test]
async fn drafts_left_waiting_become_ready_once_the_host_removes_the_model() {
    let client = Client::new(Some(FakeModel::never_replying())).await;
    client.draft().await;
    let client = Client {
        app: client.app.restarted(None),
        token: client.token,
    };

    assert!(client.app.process_next_draft().await);

    assert_eq!(client.states().await, ["ready"]);
}

#[tokio::test]
async fn suggested_details_nobody_has_seen_are_not_approved() {
    let client = Client::new(Some(FakeModel::replying(Ok(toolbox())))).await;
    let id = client.draft().await;
    client.edit(id, json!({ "name": "Tackle box" })).await;
    let shown = client.get(id).await;
    assert!(client.app.process_next_draft().await);

    let path = format!("{DRAFTS}/{id}/approve");
    let approval = json!({ "revision": shown["revision"] });
    let (status, _) = client.send(Method::POST, &path, approval).await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(client.get(id).await["tags"], json!(["Storage"]));
}

#[tokio::test]
async fn a_result_that_changes_nothing_does_not_get_in_the_way_of_approving() {
    let client = Client::new(Some(FakeModel::replying(Ok(toolbox())))).await;
    let id = client.draft().await;
    let everything = json!({
        "name": "Tackle box", "description": null, "tags": [], "is_container": false,
    });
    client.edit(id, everything).await;
    let shown = client.get(id).await;

    assert!(client.app.process_next_draft().await);

    assert_eq!(client.get(id).await["revision"], shown["revision"]);
}

const MINUTE: Duration = Duration::from_secs(60);

fn outage() -> DetailSuggestionError {
    DetailSuggestionError::Unavailable("10.0.0.5 refused".into())
}

fn wrong_key() -> DetailSuggestionError {
    DetailSuggestionError::Refused("it answered 401 for key sk-1".into())
}

fn switched_off() -> DetailSuggestionError {
    DetailSuggestionError::Unreachable("10.0.0.5 did not answer".into())
}

#[tokio::test(start_paused = true)]
async fn drafts_wait_as_long_as_it_takes_for_the_model_to_be_usable() {
    for (error, problem) in [(switched_off(), "unreachable"), (wrong_key(), "refused")] {
        let model = FakeModel::replying(Err(error));
        let client = Client::new(Some(model.clone())).await;
        let id = client.draft().await;
        client.draft().await;
        let worker = tokio::spawn(client.app.run_worker());

        tokio::time::sleep(7 * 24 * 60 * MINUTE).await;

        assert_eq!(client.states().await, vec!["waiting"; 2]);
        let draft = client.get(id).await;
        assert_eq!(draft["model_problem"], problem);
        assert_eq!(draft["retrying"], false);
        assert!(!draft.to_string().contains("sk-1"));
        assert!(!draft.to_string().contains("10.0.0.5"));

        model.reply(Ok(toolbox()));
        tokio::time::sleep(MINUTE).await;

        assert_eq!(client.states().await, vec!["ready"; 2]);
        assert_eq!(client.get(id).await["model_problem"], Value::Null);
        client.app.stop_worker();
        worker.await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_model_that_is_down_is_asked_about_one_draft_at_a_time_and_not_too_often() {
    let model = FakeModel::replying(Err(switched_off()));
    let client = Client::new(Some(model.clone())).await;
    for _ in 0..50 {
        client.draft().await;
    }
    let worker = tokio::spawn(client.app.run_worker());

    tokio::time::sleep(10 * MINUTE).await;

    let asked = model.asked().len();
    assert!((19..=21).contains(&asked), "asked {asked} times");
    client.app.stop_worker();
    worker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_model_that_is_down_does_not_use_up_attempts_a_draft_has_left() {
    let model = FakeModel::replying(Err(outage()));
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;
    assert!(client.app.process_next_draft().await);
    tokio::time::advance(MINUTE).await;

    model.reply(Err(switched_off()));
    for _ in 0..10 {
        assert!(client.app.process_next_draft().await);
    }
    model.reply(Err(outage()));
    use_up_attempts(&client).await;

    assert_eq!(client.get(id).await["state"], "failed");
    assert_eq!(model.asked().len(), 6 + 10);
}

/// Lets every automatic attempt at the waiting drafts go by.
async fn use_up_attempts(client: &Client) {
    for _ in 0..12 {
        while client.app.process_next_draft().await {}
        tokio::time::advance(60 * MINUTE).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_failed_draft_is_tried_again_after_growing_delays_until_it_runs_out_of_attempts() {
    let model = FakeModel::replying(Err(outage()));
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;
    assert_eq!(client.get(id).await["retrying"], false);

    for minutes in [1, 5, 15, 60, 240] {
        assert!(client.app.process_next_draft().await);
        let draft = client.get(id).await;
        assert_eq!(draft["state"], "waiting");
        assert_eq!(draft["retrying"], true);
        tokio::time::advance(minutes * MINUTE - Duration::from_secs(1)).await;
        assert!(!client.app.process_next_draft().await);
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    assert!(client.app.process_next_draft().await);

    let draft = client.get(id).await;
    assert_eq!(draft["state"], "failed");
    assert_eq!(draft["retrying"], false);
    assert_eq!(model.asked().len(), 6);
    tokio::time::advance(24 * 60 * MINUTE).await;
    assert!(!client.app.process_next_draft().await);
}

#[tokio::test(start_paused = true)]
async fn a_failed_draft_keeps_its_photo_and_can_be_filled_in_by_hand() {
    let client = Client::new(Some(FakeModel::replying(Err(outage())))).await;
    let id = client.draft().await;

    use_up_attempts(&client).await;

    let failed = client.get(id).await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["name"], Value::Null);
    assert!(!failed.to_string().contains("10.0.0.5"));
    client.edit(id, json!({ "name": "Spanner" })).await;
    let asset = client.approve(id).await;
    assert_eq!(asset["name"], "Spanner");
    assert_eq!(asset["has_photo"], true);
}

#[tokio::test]
async fn shutting_down_puts_the_draft_being_processed_back_in_the_queue() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;

    tokio::join!(client.app.process_next_draft(), async {
        while model.asked().is_empty() {
            tokio::task::yield_now().await;
        }
        client.app.stop_worker();
    });

    assert_eq!(client.get(id).await["state"], "waiting");
    let app = client
        .app
        .restarted(Some(FakeModel::replying(Ok(toolbox()))));
    assert!(app.process_next_draft().await);
    assert_eq!(client.get(id).await["state"], "ready");
}

#[tokio::test(start_paused = true)]
async fn a_result_is_saved_once_the_database_is_back() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;

    tokio::join!(
        while_processing(&client, &model, toolbox(), async {
            client.app.store.take_database_down();
        }),
        async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            client.app.store.bring_database_back();
        },
    );

    assert_eq!(client.get(id).await["name"], "Toolbox");
    assert_eq!(model.asked().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_worker_picks_up_new_drafts_until_it_is_stopped() {
    let client = Client::new(Some(FakeModel::replying(Ok(toolbox())))).await;
    let worker = tokio::spawn(client.app.run_worker());
    let id = client.draft().await;

    while client.get(id).await["state"] != "ready" {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    client.app.stop_worker();
    worker.await.unwrap();
}

/// Starts on the next draft, then disappears as a killed server would.
async fn crash_while_processing(app: &TestApp, model: &FakeModel) {
    let asked = model.asked().len();
    tokio::select! {
        _ = app.process_next_draft() => panic!("the draft was finished"),
        () = async {
            while model.asked().len() == asked {
                tokio::task::yield_now().await;
            }
        } => {}
    }
}

#[tokio::test(start_paused = true)]
async fn a_draft_left_processing_by_a_crash_goes_back_in_the_queue() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let (id, next) = (client.draft().await, client.draft().await);
    crash_while_processing(&client.app, &model).await;
    assert_eq!(client.states().await, ["processing", "waiting"]);

    let server = client
        .app
        .restarted(Some(FakeModel::replying(Ok(toolbox()))));
    assert!(!server.process_next_draft().await);
    tokio::time::advance(MINUTE).await;
    assert!(server.process_next_draft().await);

    assert_eq!(client.states().await, ["waiting", "waiting"]);
    assert_eq!(client.get(id).await["retrying"], true);
    assert!(server.process_next_draft().await);
    assert_eq!(client.get(next).await["state"], "ready");
    tokio::time::advance(MINUTE).await;
    assert!(server.process_next_draft().await);
    assert_eq!(client.get(id).await["name"], "Toolbox");
}

#[tokio::test(start_paused = true)]
async fn another_server_leaves_a_slow_draft_to_the_server_working_on_it() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;
    let other_model = FakeModel::replying(Ok(toolbox()));
    let other_server = client.app.restarted(Some(other_model.clone()));

    let slow = SuggestedDetails::new("Slow answer", "", &[] as &[&str], false);
    while_processing(&client, &model, slow, async {
        for _ in 0..3 * 60 {
            tokio::time::sleep(MINUTE).await;
            assert!(!other_server.process_next_draft().await);
        }
    })
    .await;

    assert_eq!(client.get(id).await["name"], "Slow answer");
    assert!(other_model.asked().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_server_that_lost_its_draft_does_not_overwrite_the_newer_attempt() {
    let frozen_model = FakeModel::never_replying();
    let client = Client::new(Some(frozen_model.clone())).await;
    let id = client.draft().await;
    let model = FakeModel::never_replying();
    let other_server = client.app.restarted(Some(model.clone()));
    let mut frozen = Box::pin(client.app.process_next_draft());
    while frozen_model.asked().is_empty() {
        tokio::select! {
            biased;
            _ = &mut frozen => panic!("the draft was finished"),
            () = tokio::task::yield_now() => {}
        }
    }

    tokio::time::advance(MINUTE).await;
    assert!(other_server.process_next_draft().await);
    tokio::time::advance(MINUTE).await;
    let (newer, ()) = tokio::join!(other_server.process_next_draft(), async {
        while model.asked().is_empty() {
            tokio::task::yield_now().await;
        }
        let late = SuggestedDetails::new("Late answer", "", &["Late"], false);
        frozen_model.reply(Ok(late));
        assert!(frozen.await);
        assert_eq!(client.get(id).await["state"], "processing");
        assert_eq!(client.get(id).await["name"], Value::Null);
        model.reply(Ok(toolbox()));
    });

    assert!(newer);
    let draft = client.get(id).await;
    assert_eq!(draft["name"], "Toolbox");
    assert_eq!(draft["tags"], json!(["Storage"]));
}

#[tokio::test(start_paused = true)]
async fn a_draft_that_crashes_the_server_every_time_runs_out_of_attempts() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;

    for _ in 0..6 {
        crash_while_processing(&client.app, &model).await;
        tokio::time::advance(MINUTE).await;
        assert!(client.app.process_next_draft().await);
        tokio::time::advance(240 * MINUTE).await;
    }

    assert_eq!(client.get(id).await["state"], "failed");
    assert!(!client.app.process_next_draft().await);
    assert_eq!(model.asked().len(), 6);
}

#[tokio::test(start_paused = true)]
async fn a_draft_discarded_after_a_crash_does_not_hold_up_the_queue() {
    let model = FakeModel::never_replying();
    let client = Client::new(Some(model.clone())).await;
    let (id, next) = (client.draft().await, client.draft().await);
    crash_while_processing(&client.app, &model).await;
    client.discard(id).await;

    tokio::time::advance(MINUTE).await;
    model.reply(Ok(toolbox()));
    assert!(client.app.process_next_draft().await);

    assert_eq!(client.get(next).await["state"], "ready");
}

#[tokio::test(start_paused = true)]
async fn a_draft_that_breaks_the_worker_is_a_failed_attempt() {
    let client = Client::new(Some(FakeModel::panicking())).await;
    client.draft().await;
    client.draft().await;

    assert!(client.app.process_next_draft().await);
    assert!(client.app.process_next_draft().await);

    assert_eq!(client.states().await, ["waiting", "waiting"]);
    use_up_attempts(&client).await;
    assert_eq!(client.states().await, ["failed", "failed"]);
}

#[tokio::test(start_paused = true)]
async fn a_result_that_can_never_be_saved_does_not_hold_up_the_queue() {
    let client = Client::new(Some(FakeModel::replying(Ok(toolbox())))).await;
    client.app.store.refuse_results();
    let id = client.draft().await;

    let processed = tokio::time::timeout(5 * MINUTE, client.app.process_next_draft()).await;

    assert_eq!(processed, Ok(true));
    assert_eq!(client.get(id).await["retrying"], true);
}

#[tokio::test(start_paused = true)]
async fn retrying_a_failed_draft_puts_it_back_in_the_queue_and_keeps_its_edits() {
    let model = FakeModel::replying(Err(outage()));
    let client = Client::new(Some(model.clone())).await;
    let id = client.draft().await;
    client.edit(id, json!({ "name": "Tackle box" })).await;
    use_up_attempts(&client).await;
    assert_eq!(client.get(id).await["state"], "failed");

    for _ in 0..2 {
        assert_eq!(client.retry(id).await, StatusCode::NO_CONTENT);
        let draft = client.get(id).await;
        assert_eq!(draft["state"], "waiting");
        assert_eq!(draft["retrying"], false);
    }

    assert!(client.app.process_next_draft().await);
    assert_eq!(client.get(id).await["retrying"], true);
    model.reply(Ok(toolbox()));
    tokio::time::advance(MINUTE).await;
    assert!(client.app.process_next_draft().await);
    let draft = client.get(id).await;
    assert_eq!(draft["name"], "Tackle box");
    assert_eq!(draft["description"], "Red steel toolbox");

    assert_eq!(client.retry(id).await, StatusCode::NO_CONTENT);
    assert_eq!(client.get(id).await["state"], "ready");
    client.discard(id).await;
    assert_eq!(client.retry(id).await, StatusCode::NOT_FOUND);
}

#[tokio::test(start_paused = true)]
async fn fifty_drafts_outlast_an_outage_of_an_hour_without_anyone_asking() {
    let model = FakeModel::replying(Err(outage()));
    let client = Client::new(Some(model.clone())).await;
    for _ in 0..50 {
        client.draft().await;
    }
    let worker = tokio::spawn(client.app.run_worker());

    tokio::time::sleep(60 * MINUTE).await;
    assert_eq!(client.states().await, vec!["waiting"; 50]);
    model.reply(Ok(toolbox()));
    tokio::time::sleep(60 * MINUTE).await;

    assert_eq!(client.states().await, vec!["ready"; 50]);
    client.app.stop_worker();
    worker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn every_failed_draft_in_a_workspace_can_be_retried_at_once() {
    let model = FakeModel::replying(Err(outage()));
    let client = Client::new(Some(model.clone())).await;
    client.upload_to(2).await;
    for _ in 0..50 {
        client.draft().await;
    }
    use_up_attempts(&client).await;
    assert_eq!(client.states().await, vec!["failed"; 50]);
    model.reply(Ok(toolbox()));

    let path = format!("{DRAFTS}/retry");
    let (status, _) = client.send(Method::POST, &path, json!({})).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(client.states().await, vec!["waiting"; 50]);
    while client.app.process_next_draft().await {}
    assert_eq!(client.states().await, vec!["ready"; 50]);
    let path = "/api/tenants/2/drafts";
    let (_, elsewhere) = client.send(Method::GET, path, json!({})).await;
    assert_eq!(elsewhere["data"][0]["state"], "failed");
}
