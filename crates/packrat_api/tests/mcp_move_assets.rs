mod support;

use axum::http::Method;
use packrat_domain::PermissionSlug;
use packrat_domain::user::UserId;
use serde_json::{Value, json};
use support::DATABASE_ERROR;
use support::home::{Home, refusal};

async fn move_asset(home: &Home, asset: i64, from: Option<i64>, to: Option<i64>) -> Value {
    let arguments = json!({
        "asset_id": asset,
        "last_seen_location_id": from,
        "new_location_id": to,
    });
    home.call("move_asset", arguments).await
}

async fn path(home: &Home, asset: i64) -> String {
    let found = home.get(asset).await;
    let path = &found["structuredContent"]["asset"]["path"];
    path.as_str().unwrap().into()
}

async fn tool(home: &Home, name: &str) -> Option<Value> {
    let (_, reply) = home
        .app
        .send_mcp(Some(&home.assistant), "tools/list", json!({}))
        .await;
    let tools = reply["result"]["tools"].as_array().unwrap();
    tools.iter().find(|tool| tool["name"] == name).cloned()
}

#[tokio::test]
async fn moving_a_container_takes_its_contents_and_reports_both_paths() {
    let home = Home::new("view_and_edit").await;
    let garage = home.add_container("Garage", None).await;
    let shed = home.add_container("Shed", Some(garage)).await;
    let car = home.add_container("Car", None).await;
    let toolbox = home.add_container("Red toolbox", Some(car)).await;
    let drill = home
        .add(json!({ "name": "Drill", "parent_id": toolbox }))
        .await;

    let result = move_asset(&home, toolbox, Some(car), Some(shed)).await;

    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(
        result["structuredContent"],
        json!({
            "workspace": { "id": i64::from(home.id), "name": "Home" },
            "asset_id": toolbox,
            "old_path": "Car > Red toolbox",
            "new_path": "Garage > Shed > Red toolbox",
        })
    );
    assert_eq!(
        path(&home, drill).await,
        "Garage > Shed > Red toolbox > Drill"
    );
}

#[tokio::test]
async fn an_asset_moves_to_and_from_the_top_level() {
    let home = Home::new("view_and_edit").await;
    let shed = home.add_container("Shed", None).await;
    let drill = home
        .add(json!({ "name": "Drill", "parent_id": shed }))
        .await;

    let out = move_asset(&home, drill, Some(shed), None).await;
    assert_eq!(out["structuredContent"]["old_path"], "Shed > Drill");
    assert_eq!(out["structuredContent"]["new_path"], "Drill");
    assert_eq!(path(&home, drill).await, "Drill");

    let back = move_asset(&home, drill, None, Some(shed)).await;
    assert_eq!(back["structuredContent"]["old_path"], "Drill");
    assert_eq!(back["structuredContent"]["new_path"], "Shed > Drill");
    assert_eq!(path(&home, drill).await, "Shed > Drill");
}

#[tokio::test]
async fn leaving_out_a_location_is_refused_and_not_read_as_the_top_level() {
    let home = Home::new("view_and_edit").await;
    let shed = home.add_container("Shed", None).await;
    let drill = home
        .add(json!({ "name": "Drill", "parent_id": shed }))
        .await;
    let kettle = home.add(json!({ "name": "Kettle" })).await;

    for (missing, arguments) in [
        (
            "new_location_id",
            json!({ "asset_id": drill, "last_seen_location_id": shed }),
        ),
        (
            "last_seen_location_id",
            json!({ "asset_id": kettle, "new_location_id": shed }),
        ),
    ] {
        let result = home.call("move_asset", arguments).await;
        assert!(refusal(&result).contains(missing), "{result}");
    }

    assert_eq!(path(&home, drill).await, "Shed > Drill");
    assert_eq!(path(&home, kettle).await, "Kettle");
}

#[tokio::test]
async fn the_published_schema_requires_both_locations_and_allows_null() {
    let home = Home::new("view_and_edit").await;

    let tool = tool(&home, "move_asset").await.unwrap();

    let schema = &tool["inputSchema"];
    let required = schema["required"].as_array().unwrap();
    for location in ["last_seen_location_id", "new_location_id"] {
        assert!(required.contains(&json!(location)), "{schema}");
        let types = &schema["properties"][location]["type"];
        assert_eq!(*types, json!(["integer", "null"]));
    }
}

#[tokio::test]
async fn a_move_is_refused_if_the_asset_is_not_where_it_was_last_seen() {
    let home = Home::new("view_and_edit").await;
    let shed = home.add_container("Shed", None).await;
    let car = home.add_container("Car", None).await;
    let drill = home
        .add(json!({ "name": "Drill", "parent_id": shed }))
        .await;
    let kettle = home.add(json!({ "name": "Kettle" })).await;

    for (asset, last_seen, to) in [
        (drill, Some(car), None),
        (drill, None, Some(car)),
        (kettle, Some(shed), Some(car)),
    ] {
        let result = move_asset(&home, asset, last_seen, to).await;
        assert_eq!(
            refusal(&result),
            "Nothing was moved, because the asset is not in the location you last saw. Get it again, and tell the person where it is now before moving it."
        );
    }

    assert_eq!(path(&home, drill).await, "Shed > Drill");
    assert_eq!(path(&home, kettle).await, "Kettle");
}

#[tokio::test]
async fn impossible_destinations_are_refused_with_a_reason() {
    let home = Home::new("view_and_edit").await;
    let shed = home.add_container("Shed", None).await;
    let toolbox = home.add_container("Toolbox", Some(shed)).await;
    let kettle = home.add(json!({ "name": "Kettle" })).await;
    let deleted = home.add_container("Old shed", None).await;
    home.delete(deleted).await;
    let garage = home.app.store.add_workspace("Garage");
    let ann = UserId::from(1);
    home.app.store.set_member(garage, ann, &PermissionSlug::ALL);
    let (_, elsewhere) = home
        .app
        .send(
            Method::POST,
            &format!("/api/tenants/{}/assets", i64::from(garage)),
            Some(&home.session),
            json!({ "name": "Shelf", "is_container": true }),
        )
        .await;
    let elsewhere = elsewhere["data"]["id"].as_i64().unwrap();

    let no_container = |id| {
        format!(
            "There is no container with ID {id} in the workspace Home. Search for it to find its ID."
        )
    };
    let inside = "An asset can't be moved into itself or anything it holds.";
    for (destination, expected) in [
        (999, no_container(999)),
        (deleted, no_container(deleted)),
        (elsewhere, no_container(elsewhere)),
        (
            kettle,
            format!("The asset with ID {kettle} is not a container, so it can't hold anything."),
        ),
        (shed, inside.into()),
        (toolbox, inside.into()),
    ] {
        let result = move_asset(&home, shed, None, Some(destination)).await;
        assert_eq!(refusal(&result), expected);
    }

    assert_eq!(path(&home, toolbox).await, "Shed > Toolbox");
}

#[tokio::test]
async fn a_missing_asset_can_not_be_moved() {
    let home = Home::new("view_and_edit").await;
    let drill = home.add(json!({ "name": "Drill" })).await;
    home.delete(drill).await;

    for missing in [drill, 999] {
        let result = move_asset(&home, missing, None, None).await;
        assert_eq!(
            refusal(&result),
            format!(
                "There is no asset with ID {missing} in the workspace Home. Search for it to find its ID."
            )
        );
    }
}

#[tokio::test]
async fn moving_needs_permission_from_both_the_token_and_the_person() {
    use PermissionSlug::{AssetsRead, AssetsWrite};
    let token_refusal = "This access token can't be used to change assets.";
    let person_refusal = "This person is not allowed to change assets in the workspace Home.";
    for (access, permissions, expected) in [
        ("view_and_edit", &[AssetsRead, AssetsWrite][..], None),
        ("view_and_edit", &[AssetsWrite], None),
        ("view_and_edit", &[AssetsRead], Some(person_refusal)),
        ("view_and_edit", &[], Some(person_refusal)),
        ("view", &[AssetsRead, AssetsWrite], Some(token_refusal)),
        ("view", &[AssetsWrite], Some(token_refusal)),
        ("view", &[AssetsRead], Some(token_refusal)),
        ("view", &[], Some(token_refusal)),
    ] {
        let home = Home::new(access).await;
        let shed = home.add_container("Shed", None).await;
        let drill = home.add(json!({ "name": "Drill" })).await;
        let ann = UserId::from(1);
        home.app.store.set_member(home.id, ann, permissions);

        let result = move_asset(&home, drill, None, Some(shed)).await;

        match expected {
            None => assert_eq!(result["isError"], false, "{result}"),
            Some(expected) => assert_eq!(refusal(&result), expected),
        }
        let everything = &PermissionSlug::ALL;
        home.app.store.set_member(home.id, ann, everything);
        let now = if expected.is_none() {
            "Shed > Drill"
        } else {
            "Drill"
        };
        assert_eq!(path(&home, drill).await, now, "{access} {permissions:?}");
    }
}

#[tokio::test]
async fn another_persons_assets_can_not_be_moved() {
    let home = Home::new("view_and_edit").await;
    let shed = home.add_container("Shed", None).await;
    let drill = home.add(json!({ "name": "Drill" })).await;
    let bob = UserId::from(2);
    let assistant = home.app.connect_assistant(bob, "view_and_edit").await;
    let id = i64::from(home.id);
    let arguments = json!({
        "workspace_id": id,
        "asset_id": drill,
        "last_seen_location_id": null,
        "new_location_id": shed,
    });

    let result = home
        .app
        .call_tool(&assistant, "move_asset", arguments)
        .await;

    assert_eq!(
        refusal(&result),
        format!("There is no workspace with ID {id}. List the workspaces to find the right one.")
    );
    assert_eq!(path(&home, drill).await, "Drill");
}

#[tokio::test]
async fn write_tools_are_offered_only_to_tokens_that_can_edit() {
    let viewing = Home::new("view").await;
    let editing = Home::new("view_and_edit").await;

    assert!(tool(&viewing, "move_asset").await.is_none());
    for name in ["list_workspaces", "search_assets", "get_asset"] {
        assert!(tool(&viewing, name).await.is_some(), "{name}");
        assert!(tool(&editing, name).await.is_some(), "{name}");
    }
    let annotations = &tool(&editing, "move_asset").await.unwrap()["annotations"];
    assert_eq!(annotations["readOnlyHint"], false);
    assert_eq!(annotations["destructiveHint"], false);
}

#[tokio::test]
async fn database_details_are_not_shown_when_moving_assets() {
    let home = Home::new("view_and_edit").await;
    home.app.store.take_database_down();

    let result = move_asset(&home, 1, None, None).await;

    assert!(!refusal(&result).contains(DATABASE_ERROR));
}
