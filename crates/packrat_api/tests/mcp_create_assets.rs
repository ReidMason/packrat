mod support;

use axum::http::Method;
use packrat_domain::PermissionSlug;
use packrat_domain::user::UserId;
use serde_json::{Value, json};
use support::DATABASE_ERROR;
use support::home::{Home, refusal};

async fn tags(home: &Home) -> Value {
    let path = format!("/api/tenants/{}/tags/search", i64::from(home.id));
    let (_, body) = home
        .app
        .send(Method::POST, &path, Some(&home.session), json!({}))
        .await;
    body["data"].clone()
}

async fn assert_nothing_named(home: &Home, text: &str) {
    let found = home.search(text).await;
    assert_eq!(found["structuredContent"]["assets"], json!([]));
}

#[tokio::test]
async fn an_asset_is_created_with_all_its_details() {
    let home = Home::new("view_and_edit").await;
    let garage = home.add_container("Garage", None).await;
    let shelf = home.add_container("Shelf", Some(garage)).await;

    let result = home
        .call(
            "create_asset",
            json!({
                "name": "  Toolbox ",
                "description": "Red, dented",
                "tags": ["tools", "Metal", "metal"],
                "location_id": shelf,
                "is_container": true,
            }),
        )
        .await;

    assert_eq!(result["isError"], false, "{result}");
    let created = &result["structuredContent"];
    let id = created["asset"]["id"].as_i64().unwrap();
    assert_eq!(
        *created,
        json!({
            "workspace": { "id": i64::from(home.id), "name": "Home" },
            "asset": {
                "id": id,
                "name": "Toolbox",
                "path": "Garage > Shelf > Toolbox",
                "location_id": shelf,
                "description": "Red, dented",
                "tags": ["Metal", "tools"],
                "is_container": true,
            },
            "at_top_level": false,
        })
    );
    let stored = home.get(id).await;
    assert_eq!(stored["structuredContent"]["asset"], created["asset"]);
}

#[tokio::test]
async fn an_asset_created_without_a_location_is_plainly_at_the_top_level() {
    let home = Home::new("view_and_edit").await;

    let result = home.call("create_asset", json!({ "name": "Drill" })).await;

    let created = &result["structuredContent"];
    assert_eq!(created["at_top_level"], true, "{result}");
    assert_eq!(created["asset"]["path"], "Drill");
    assert_eq!(created["asset"]["location_id"], Value::Null);
    assert_eq!(created["asset"]["description"], Value::Null);
    assert_eq!(created["asset"]["tags"], json!([]));
    assert_eq!(created["asset"]["is_container"], false);
}

#[tokio::test]
async fn invalid_assets_are_refused_and_leave_nothing_behind() {
    let home = Home::new("view_and_edit").await;
    let kettle = home.add(json!({ "name": "Kettle" })).await;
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
    for (arguments, expected) in [
        (
            json!({ "name": " " }),
            "An asset's name can't be blank.".into(),
        ),
        (
            json!({ "name": "Drill", "tags": ["tools", " "] }),
            "A tag can't be blank.".into(),
        ),
        (
            json!({ "name": "Drill", "tags": ["tools"], "location_id": 999 }),
            no_container(999),
        ),
        (
            json!({ "name": "Drill", "location_id": elsewhere }),
            no_container(elsewhere),
        ),
        (
            json!({ "name": "Drill", "location_id": kettle }),
            format!("The asset with ID {kettle} is not a container, so it can't hold anything."),
        ),
    ] {
        let result = home.call("create_asset", arguments).await;
        assert_eq!(refusal(&result), expected);
    }

    assert_nothing_named(&home, "Drill").await;
    assert_eq!(tags(&home).await, json!([]));
}

#[tokio::test]
async fn a_misnamed_location_is_refused_and_not_read_as_the_top_level() {
    let home = Home::new("view_and_edit").await;
    let shed = home.add_container("Shed", None).await;

    let arguments = json!({ "name": "Drill", "container_id": shed });
    let result = home.call("create_asset", arguments).await;

    assert!(refusal(&result).contains("container_id"), "{result}");
    assert_nothing_named(&home, "Drill").await;
}

#[tokio::test]
async fn creating_needs_permission_from_both_the_token_and_the_person() {
    use PermissionSlug::{AssetsRead, AssetsWrite};
    let token_refusal = "This access token can't be used to change assets.";
    let person_refusal = "This person is not allowed to change assets in the workspace Home.";
    for (access, permissions, expected) in [
        ("view_and_edit", &[AssetsWrite][..], None),
        ("view_and_edit", &[AssetsRead], Some(person_refusal)),
        ("view", &[AssetsRead, AssetsWrite], Some(token_refusal)),
        ("view", &[AssetsRead], Some(token_refusal)),
    ] {
        let home = Home::new(access).await;
        let ann = UserId::from(1);
        home.app.store.set_member(home.id, ann, permissions);

        let result = home.call("create_asset", json!({ "name": "Drill" })).await;

        match expected {
            None => assert_eq!(result["isError"], false, "{result}"),
            Some(expected) => {
                assert_eq!(refusal(&result), expected);
                let everything = &PermissionSlug::ALL;
                home.app.store.set_member(home.id, ann, everything);
                assert_nothing_named(&home, "Drill").await;
            }
        }
    }
}

#[tokio::test]
async fn assets_can_not_be_created_in_another_persons_workspace() {
    let home = Home::new("view_and_edit").await;
    let bob = UserId::from(2);
    let assistant = home.app.connect_assistant(bob, "view_and_edit").await;
    let id = i64::from(home.id);

    let arguments = json!({ "workspace_id": id, "name": "Drill" });
    let result = home
        .app
        .call_tool(&assistant, "create_asset", arguments)
        .await;

    assert_eq!(
        refusal(&result),
        format!("There is no workspace with ID {id}. List the workspaces to find the right one.")
    );
    assert_nothing_named(&home, "Drill").await;
}

#[tokio::test]
async fn database_details_are_not_shown_when_creating_assets() {
    let home = Home::new("view_and_edit").await;
    home.app.store.take_database_down();

    let result = home.call("create_asset", json!({ "name": "Drill" })).await;

    assert!(!refusal(&result).contains(DATABASE_ERROR));
}
