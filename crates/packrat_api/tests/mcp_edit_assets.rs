mod support;

use packrat_domain::PermissionSlug;
use packrat_domain::user::UserId;
use serde_json::{Value, json};
use support::DATABASE_ERROR;
use support::home::{Home, WRITE_CASES, refusal};

async fn edit(home: &Home, asset: i64, mut changes: Value) -> Value {
    changes["asset_id"] = asset.into();
    home.call("edit_asset", changes).await
}

async fn stored(home: &Home, asset: i64) -> Value {
    home.get(asset).await["structuredContent"]["asset"].clone()
}

async fn add_drill(home: &Home) -> i64 {
    let shed = home.add_container("Shed", None).await;
    home.add(json!({
        "name": "Drill",
        "description": "Blue",
        "tags": ["Tools", "power"],
        "parent_id": shed,
    }))
    .await
}

#[tokio::test]
async fn every_detail_can_be_edited_at_once() {
    let home = Home::new("view_and_edit").await;
    let drill = add_drill(&home).await;
    let location = stored(&home, drill).await["location_id"].clone();

    let changes = json!({
        "name": " Cordless drill ",
        "description": "Green",
        "is_container": true,
        "add_tags": ["DIY", "tools"],
        "remove_tags": ["POWER"],
    });
    let result = edit(&home, drill, changes).await;

    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(
        result["structuredContent"],
        json!({
            "workspace": { "id": i64::from(home.id), "name": "Home" },
            "asset": {
                "id": drill,
                "name": "Cordless drill",
                "path": "Shed > Cordless drill",
                "location_id": location,
                "description": "Green",
                "tags": ["DIY", "Tools"],
                "is_container": true,
            },
        })
    );
    let now = stored(&home, drill).await;
    assert_eq!(now, result["structuredContent"]["asset"]);
}

#[tokio::test]
async fn anything_not_mentioned_is_unchanged() {
    for (change, field, expected) in [
        (json!({ "name": "Saw" }), "name", json!("Saw")),
        (json!({ "description": "Red" }), "description", json!("Red")),
        (json!({ "description": "" }), "description", Value::Null),
        (json!({ "is_container": true }), "is_container", json!(true)),
        (
            json!({ "add_tags": ["DIY"] }),
            "tags",
            json!(["DIY", "power", "Tools"]),
        ),
        (
            json!({ "remove_tags": ["tools"] }),
            "tags",
            json!(["power"]),
        ),
        (
            json!({ "name": "Saw", "description": null, "is_container": null }),
            "name",
            json!("Saw"),
        ),
    ] {
        let home = Home::new("view_and_edit").await;
        let drill = add_drill(&home).await;
        let mut expected_asset = stored(&home, drill).await;
        expected_asset[field] = expected;
        if field == "name" {
            expected_asset["path"] = json!("Shed > Saw");
        }

        let result = edit(&home, drill, change).await;

        assert_eq!(result["structuredContent"]["asset"], expected_asset);
        assert_eq!(stored(&home, drill).await, expected_asset);
    }
}

#[tokio::test]
async fn removing_a_tag_the_asset_does_not_have_changes_nothing_else() {
    let home = Home::new("view_and_edit").await;
    let drill = add_drill(&home).await;

    let changes = json!({ "name": "Saw", "remove_tags": ["garden", "power"] });
    let result = edit(&home, drill, changes).await;

    let asset = &result["structuredContent"]["asset"];
    assert_eq!(asset["name"], "Saw", "{result}");
    assert_eq!(asset["tags"], json!(["Tools"]));
}

#[tokio::test]
async fn invalid_edits_are_refused_whole() {
    let home = Home::new("view_and_edit").await;
    let drill = add_drill(&home).await;
    let shed = stored(&home, drill).await["location_id"].as_i64().unwrap();

    let nothing = "Say what to change: the name, description, tags or whether it is a container.";
    for (asset, changes, expected) in [
        (
            drill,
            json!({ "name": " ", "description": "Red" }),
            "An asset's name can't be blank.".into(),
        ),
        (
            drill,
            json!({ "name": "Saw", "add_tags": ["DIY", " "] }),
            "A tag can't be blank.".into(),
        ),
        (
            drill,
            json!({ "name": "Saw", "remove_tags": [""] }),
            "A tag can't be blank.".into(),
        ),
        (
            drill,
            json!({ "name": "Saw", "add_tags": ["DIY", "Power "], "remove_tags": ["power"] }),
            "The tag Power can't be both added and removed.".into(),
        ),
        (
            shed,
            json!({ "name": "Hut", "add_tags": ["DIY"], "is_container": false }),
            format!(
                "The asset with ID {shed} still holds other assets, so it has to stay a container. Nothing was changed."
            ),
        ),
        (drill, json!({}), nothing.into()),
        (
            drill,
            json!({ "description": null, "add_tags": [], "remove_tags": [] }),
            nothing.into(),
        ),
    ] {
        let before = stored(&home, asset).await;

        let result = edit(&home, asset, changes).await;

        assert_eq!(refusal(&result), expected);
        assert_eq!(stored(&home, asset).await, before);
    }
}

#[tokio::test]
async fn an_empty_container_can_be_unmarked() {
    let home = Home::new("view_and_edit").await;
    let shed = home.add_container("Shed", None).await;

    let result = edit(&home, shed, json!({ "is_container": false })).await;

    let asset = &result["structuredContent"]["asset"];
    assert_eq!(asset["is_container"], false, "{result}");
}

#[tokio::test]
async fn an_edit_can_not_move_an_asset() {
    let home = Home::new("view_and_edit").await;
    let drill = add_drill(&home).await;
    let before = stored(&home, drill).await;

    let changes = json!({ "name": "Saw", "location_id": null });
    let result = edit(&home, drill, changes).await;

    assert!(refusal(&result).contains("location_id"), "{result}");
    assert_eq!(stored(&home, drill).await, before);
    let description = &home.tool("edit_asset").await.unwrap()["description"];
    assert!(description.as_str().unwrap().contains("move_asset"));
}

#[tokio::test]
async fn a_missing_asset_can_not_be_edited() {
    let home = Home::new("view_and_edit").await;
    let drill = home.add(json!({ "name": "Drill" })).await;
    home.delete(drill).await;

    for missing in [drill, 999] {
        for changes in [json!({ "name": "Saw" }), json!({ "is_container": false })] {
            let result = edit(&home, missing, changes).await;
            assert_eq!(
                refusal(&result),
                format!(
                    "There is no asset with ID {missing} in the workspace Home. Search for it to find its ID."
                )
            );
        }
    }
}

#[tokio::test]
async fn editing_needs_permission_from_both_the_token_and_the_person() {
    for (access, permissions, expected) in WRITE_CASES {
        let home = Home::new(access).await;
        let drill = home.add(json!({ "name": "Drill" })).await;
        home.allow(permissions);

        let result = edit(&home, drill, json!({ "name": "Saw" })).await;

        match expected {
            None => assert_eq!(result["isError"], false, "{result}"),
            Some(expected) => assert_eq!(refusal(&result), expected),
        }
        home.allow(&PermissionSlug::ALL);
        let name = if expected.is_none() { "Saw" } else { "Drill" };
        assert_eq!(stored(&home, drill).await["name"], name);
    }
}

#[tokio::test]
async fn another_persons_assets_can_not_be_edited() {
    let home = Home::new("view_and_edit").await;
    let drill = home.add(json!({ "name": "Drill" })).await;
    let bob = UserId::from(2);
    let assistant = home.app.connect_assistant(bob, "view_and_edit").await;
    let bobs = home.app.store.add_workspace("Bob's place");
    let everything = &PermissionSlug::ALL;
    home.app.store.set_member(bobs, bob, everything);

    for (workspace, expected) in [
        (home.id, "There is no workspace with ID"),
        (bobs, "There is no asset with ID"),
    ] {
        let arguments = json!({
            "workspace_id": i64::from(workspace),
            "asset_id": drill,
            "name": "Saw",
        });
        let result = home
            .app
            .call_tool(&assistant, "edit_asset", arguments)
            .await;
        assert!(refusal(&result).starts_with(expected), "{result}");
    }

    assert_eq!(stored(&home, drill).await["name"], "Drill");
}

#[tokio::test]
async fn database_details_are_not_shown_when_editing_assets() {
    let home = Home::new("view_and_edit").await;
    home.app.store.take_database_down();

    let result = edit(&home, 1, json!({ "name": "Saw" })).await;

    assert!(!refusal(&result).contains(DATABASE_ERROR));
}

#[tokio::test]
async fn an_edit_that_can_not_be_read_back_is_reported_as_saved() {
    let home = Home::new("view_and_edit").await;
    let drill = add_drill(&home).await;
    home.app.store.take_database_down_after_next_edit();

    let result = edit(&home, drill, json!({ "name": "Saw" })).await;

    assert_eq!(
        refusal(&result),
        format!(
            "The edit to the asset with ID {drill} was saved, but the asset couldn't be read back. Don't make the edit again. Get the asset later to see how it is now."
        )
    );
    home.app.store.bring_database_back();
    assert_eq!(stored(&home, drill).await["name"], "Saw");
}
