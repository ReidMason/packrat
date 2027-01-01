mod support;

use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;
use serde_json::{Value, json};
use support::{DATABASE_ERROR, TestApp};

/// Ann's workspace, "Home", with an assistant connected to it.
struct Home {
    app: TestApp,
    id: TenantId,
    session: String,
    assistant: String,
}

impl Home {
    async fn new() -> Self {
        let app = TestApp::new();
        let ann = UserId::from(1);
        let id = app.store.add_workspace("Home");
        app.store.set_member(id, ann, &PermissionSlug::ALL);
        let session = app.sign_in_as(ann);
        let assistant = app.connect_assistant(ann, "view").await;
        Self {
            app,
            id,
            session,
            assistant,
        }
    }

    async fn add(&self, asset: Value) -> i64 {
        let path = format!("/api/tenants/{}/assets", i64::from(self.id));
        let (status, body) = self
            .app
            .send(Method::POST, &path, Some(&self.session), asset)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"]["id"].as_i64().unwrap()
    }

    async fn add_container(&self, name: &str, location: Option<i64>) -> i64 {
        self.add(json!({ "name": name, "is_container": true, "parent_id": location }))
            .await
    }

    async fn search(&self, text: &str) -> Value {
        let arguments = json!({ "workspace_id": i64::from(self.id), "text": text });
        self.app
            .call_tool(&self.assistant, "search_assets", arguments)
            .await
    }

    async fn get(&self, asset: i64) -> Value {
        let arguments = json!({ "workspace_id": i64::from(self.id), "asset_id": asset });
        self.app
            .call_tool(&self.assistant, "get_asset", arguments)
            .await
    }

    async fn delete(&self, asset: i64) {
        let path = format!("/api/tenants/{}/assets/{asset}", i64::from(self.id));
        let (status, _) = self
            .app
            .send(Method::DELETE, &path, Some(&self.session), Value::Null)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}

fn names(assets: &Value) -> Vec<&str> {
    let assets = assets.as_array().unwrap().iter();
    assets.map(|a| a["name"].as_str().unwrap()).collect()
}

fn refusal(result: &Value) -> &str {
    assert_eq!(result["isError"], true, "{result}");
    result["content"][0]["text"].as_str().unwrap()
}

fn not_found(asset: i64) -> String {
    format!(
        "There is no asset with ID {asset} in the workspace Home. Search for it to find its ID."
    )
}

#[tokio::test]
async fn search_returns_every_match_with_details_that_tell_them_apart() {
    let home = Home::new().await;
    let shed = home.add_container("Shed", None).await;
    let red = home.add_container("Red toolbox", Some(shed)).await;
    let car = home.add_container("Car", None).await;
    let in_shed = home
        .add(json!({
            "name": "Drill",
            "description": "Cordless, 18V",
            "parent_id": red,
            "tags": ["Tool", "Electric"],
        }))
        .await;
    let in_car = home.add(json!({ "name": "Drill", "parent_id": car })).await;
    let loose = home
        .add(json!({ "name": "Charger", "description": "For the drill" }))
        .await;
    home.add(json!({ "name": "Kettle" })).await;

    let result = home.search(" dRILL ").await;

    assert_eq!(result["isError"], false, "{result}");
    let found = &result["structuredContent"];
    assert_eq!(
        found["workspace"],
        json!({ "id": i64::from(home.id), "name": "Home" })
    );
    let mut assets = found["assets"].as_array().unwrap().clone();
    assets.sort_by_key(|asset| asset["id"].as_i64());
    assert_eq!(
        assets,
        [
            json!({
                "id": in_shed,
                "name": "Drill",
                "path": "Shed > Red toolbox > Drill",
                "location_id": red,
                "description": "Cordless, 18V",
                "tags": ["Electric", "Tool"],
                "is_container": false,
            }),
            json!({
                "id": in_car,
                "name": "Drill",
                "path": "Car > Drill",
                "location_id": car,
                "description": null,
                "tags": [],
                "is_container": false,
            }),
            json!({
                "id": loose,
                "name": "Charger",
                "path": "Charger",
                "location_id": null,
                "description": "For the drill",
                "tags": [],
                "is_container": false,
            }),
        ]
    );
}

#[tokio::test]
async fn getting_an_asset_shows_only_what_it_directly_holds() {
    let home = Home::new().await;
    let shed = home.add_container("Shed", None).await;
    let toolbox = home.add_container("Red toolbox", Some(shed)).await;
    let tray = home.add_container("Tray", Some(toolbox)).await;
    home.add(json!({ "name": "Drill bit", "parent_id": tray }))
        .await;

    let result = home.get(toolbox).await;

    assert_eq!(result["isError"], false, "{result}");
    let asset = |id, name, path, location| {
        json!({
            "id": id,
            "name": name,
            "path": path,
            "location_id": location,
            "description": null,
            "tags": [],
            "is_container": true,
        })
    };
    assert_eq!(
        result["structuredContent"],
        json!({
            "workspace": { "id": i64::from(home.id), "name": "Home" },
            "asset": asset(toolbox, "Red toolbox", "Shed > Red toolbox", shed),
            "contents": [asset(tray, "Tray", "Shed > Red toolbox > Tray", toolbox)],
        })
    );
}

#[tokio::test]
async fn deleted_assets_are_not_found() {
    let home = Home::new().await;
    let toolbox = home.add_container("Toolbox", None).await;
    let old = home
        .add(json!({ "name": "Old drill", "parent_id": toolbox }))
        .await;
    home.add(json!({ "name": "New drill", "parent_id": toolbox }))
        .await;
    home.delete(old).await;

    let found = home.search("drill").await;
    assert_eq!(names(&found["structuredContent"]["assets"]), ["New drill"]);

    let held = home.get(toolbox).await;
    assert_eq!(names(&held["structuredContent"]["contents"]), ["New drill"]);

    assert_eq!(refusal(&home.get(old).await), not_found(old));
}

#[tokio::test]
async fn an_asset_in_another_workspace_looks_like_a_missing_one() {
    let home = Home::new().await;
    let drill = home.add(json!({ "name": "Drill" })).await;
    let garage = home.app.store.add_workspace("Garage");
    let ann = UserId::from(1);
    home.app.store.set_member(garage, ann, &PermissionSlug::ALL);
    let garage = Home { id: garage, ..home };

    let expected = not_found(drill).replace("Home", "Garage");
    assert_eq!(refusal(&garage.get(drill).await), expected);
    let found = garage.search("drill").await;
    assert_eq!(found["isError"], false);
    assert_eq!(found["structuredContent"]["assets"], json!([]));
}

#[tokio::test]
async fn a_blank_search_is_refused() {
    let home = Home::new().await;
    home.add(json!({ "name": "Drill" })).await;

    for blank in ["", "  "] {
        assert_eq!(
            refusal(&home.search(blank).await),
            "Say what to look for: part of an asset's name or description."
        );
    }
}

#[tokio::test]
async fn another_persons_workspace_looks_like_a_missing_one() {
    let home = Home::new().await;
    let drill = home.add(json!({ "name": "Drill" })).await;
    let bob = UserId::from(2);
    let bobs = home.app.store.add_workspace("Bob's place");
    home.app.store.set_member(bobs, bob, &PermissionSlug::ALL);
    let assistant = home.app.connect_assistant(bob, "view_and_edit").await;
    let missing = TenantId::from(999);

    let bob_at = |id| Home {
        app: home.app.restarted(None),
        id,
        session: home.session.clone(),
        assistant: assistant.clone(),
    };
    for id in [home.id, missing] {
        let target = bob_at(id);
        let expected = format!(
            "There is no workspace with ID {}. List the workspaces to find the right one.",
            i64::from(id)
        );
        assert_eq!(refusal(&target.search("drill").await), expected);
        assert_eq!(refusal(&target.get(drill).await), expected);
    }
}

#[tokio::test]
async fn losing_permission_to_view_takes_effect_on_the_next_call() {
    let home = Home::new().await;
    let drill = home.add(json!({ "name": "Drill" })).await;
    let ann = UserId::from(1);
    for permissions in [&[][..], &[PermissionSlug::AssetsWrite]] {
        home.app.store.set_member(home.id, ann, permissions);

        let expected = "This person is not allowed to view assets in the workspace Home.";
        assert_eq!(refusal(&home.search("drill").await), expected);
        assert_eq!(refusal(&home.get(drill).await), expected);
    }

    let read = &[PermissionSlug::AssetsRead];
    home.app.store.set_member(home.id, ann, read);

    assert_eq!(home.search("drill").await["isError"], false);
    assert_eq!(home.get(drill).await["isError"], false);
}

#[tokio::test]
async fn a_revoked_access_token_finds_nothing() {
    let home = Home::new().await;
    home.app.store.revoke_access_tokens(UserId::from(1));

    for tool in ["search_assets", "get_asset"] {
        let call = json!({ "name": tool, "arguments": {} });
        let (status, _) = home
            .app
            .send_mcp(Some(&home.assistant), "tools/call", call)
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn database_details_are_not_shown_when_finding_assets() {
    let home = Home::new().await;
    home.app.store.take_database_down();

    for result in [home.search("drill").await, home.get(1).await] {
        assert_eq!(result["isError"], true);
        assert!(!result.to_string().contains(DATABASE_ERROR));
    }
}

#[tokio::test]
async fn finding_assets_is_marked_as_read_only() {
    let home = Home::new().await;

    let (_, reply) = home
        .app
        .send_mcp(Some(&home.assistant), "tools/list", json!({}))
        .await;

    let tools = reply["result"]["tools"].as_array().unwrap();
    for name in ["search_assets", "get_asset"] {
        let tool = tools.iter().find(|t| t["name"] == name).unwrap();
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{name}");
    }
}
