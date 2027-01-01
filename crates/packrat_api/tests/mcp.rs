mod support;

use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use packrat_domain::user::UserId;
use serde_json::{Value, json};
use support::home::Home;
use support::{DATABASE_ERROR, TestApp};

const READ: &[PermissionSlug] = &[PermissionSlug::AssetsRead];

#[tokio::test]
async fn an_assistant_lists_only_its_users_workspaces() {
    let app = TestApp::new();
    let (ann, bob) = (UserId::from(1), UserId::from(2));
    let home = app.store.add_workspace("Home");
    let garage = app.store.add_workspace("Garage");
    let bobs = app.store.add_workspace("Bob's place");
    app.store.set_member(home, ann, &PermissionSlug::ALL);
    app.store.set_member(garage, ann, READ);
    app.store.set_member(bobs, bob, &PermissionSlug::ALL);

    for access in ["view", "view_and_edit"] {
        let token = app.connect_assistant(ann, access).await;
        let result = app.call_tool(&token, "list_workspaces", json!({})).await;

        assert_eq!(result["isError"], false);
        assert_eq!(
            result["structuredContent"],
            json!({ "workspaces": [
                { "id": i64::from(garage), "name": "Garage" },
                { "id": i64::from(home), "name": "Home" },
            ] })
        );
    }
}

async fn status(app: &TestApp, credential: Option<&str>) -> StatusCode {
    app.send_mcp(credential, "tools/list", json!({})).await.0
}

#[tokio::test]
async fn listing_workspaces_is_marked_as_read_only() {
    let app = TestApp::new();
    let token = app.connect_assistant(UserId::from(1), "view").await;

    let (_, reply) = app.send_mcp(Some(&token), "tools/list", json!({})).await;

    let tools = reply["result"]["tools"].as_array().unwrap();
    let tool = tools.iter().find(|t| t["name"] == "list_workspaces");
    assert_eq!(tool.unwrap()["annotations"]["readOnlyHint"], true);
}

#[tokio::test]
async fn each_kind_of_token_is_offered_exactly_its_own_tools() {
    let reading = ["get_asset", "list_workspaces", "search_assets"];
    let everything = [
        "create_asset",
        "edit_asset",
        "get_asset",
        "list_workspaces",
        "move_asset",
        "search_assets",
    ];
    for (access, expected) in [("view", &reading[..]), ("view_and_edit", &everything)] {
        let tools = Home::new(access).await.tools().await;
        let mut names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        names.sort();
        assert_eq!(names, expected, "{access}");

        for tool in tools {
            let annotations = &tool["annotations"];
            let reads = reading.iter().any(|name| tool["name"] == *name);
            assert_eq!(annotations["readOnlyHint"], reads, "{tool}");
            if !reads {
                assert_eq!(annotations["destructiveHint"], false, "{tool}");
            }
        }
    }
}

#[tokio::test]
async fn clients_can_connect_with_either_protocol_lifecycle() {
    let app = TestApp::new();
    let home = app.store.add_workspace("Home");
    app.store.set_member(home, UserId::from(1), READ);
    let token = app.connect_assistant(UserId::from(1), "view").await;

    let initialize = json!({
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": { "name": "test", "version": "0" },
    });
    let (status, reply) = app.send_mcp(Some(&token), "initialize", initialize).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply["result"]["serverInfo"]["name"], "packrat");
    let instructions = &reply["result"]["instructions"];
    for rule in [
        "without asking for confirmation",
        "ask which one they mean",
        "report what changed",
        "Ask before creating a container that does not exist",
        "turning an asset into a container",
        "unless they already told you to",
    ] {
        assert!(instructions.as_str().unwrap().contains(rule), "{rule}");
    }

    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "0" },
    });
    let list = json!({ "_meta": meta });
    let call = json!({ "_meta": meta, "name": "list_workspaces", "arguments": {} });
    for (method, tool, params) in [
        ("server/discover", None, list.clone()),
        ("tools/list", None, list),
        ("tools/call", Some("list_workspaces"), call),
    ] {
        let mut headers = vec![
            ("host", "localhost:3000"),
            ("mcp-protocol-version", "2026-07-28"),
            ("mcp-method", method),
        ];
        headers.extend(tool.map(|tool| ("mcp-name", tool)));
        let (status, reply) = app
            .send_mcp_with(Some(&token), &headers, method, params)
            .await;
        assert_eq!(status, StatusCode::OK, "{method}: {reply}");
        assert!(reply["result"].is_object(), "{method}: {reply}");
        if method == "server/discover" {
            assert_eq!(reply["result"]["instructions"], *instructions);
        }
        if method == "tools/list" {
            assert_eq!(reply["result"]["cacheScope"], "private");
        }
    }
}

#[tokio::test]
async fn only_working_access_tokens_are_accepted() {
    let app = TestApp::new();
    let (ann, bob) = (UserId::from(1), UserId::from(2));
    let token = app.connect_assistant(ann, "view_and_edit").await;
    let bobs = app.connect_assistant(bob, "view").await;
    let session = app.sign_in();
    let unknown = format!("packrat_{}", "0".repeat(64));

    assert_eq!(status(&app, Some(&token)).await, StatusCode::OK);
    for refused in [
        None,
        Some(""),
        Some("nonsense"),
        Some(unknown.as_str()),
        Some(session.as_str()),
        Some(&format!("packrat_{session}")),
        Some(token.trim_start_matches("packrat_")),
    ] {
        let found = status(&app, refused).await;
        assert_eq!(found, StatusCode::UNAUTHORIZED, "{refused:?}");
    }

    app.store.revoke_access_tokens(ann);

    assert_eq!(status(&app, Some(&token)).await, StatusCode::UNAUTHORIZED);
    assert_eq!(status(&app, Some(&bobs)).await, StatusCode::OK);
}

#[tokio::test]
async fn signing_out_leaves_access_tokens_working() {
    let app = TestApp::new();
    let session = app.sign_in();
    let request = json!({ "name": "Laptop", "access": "view" });
    let path = "/api/me/access-tokens";
    let (_, body) = app.send(Method::POST, path, Some(&session), request).await;
    let token = body["data"]["secret"].as_str().unwrap();

    let (signed_out, _) = app
        .send(Method::POST, "/api/logout", Some(&session), Value::Null)
        .await;

    assert_eq!(signed_out, StatusCode::NO_CONTENT);
    assert_eq!(status(&app, Some(token)).await, StatusCode::OK);
}

#[tokio::test]
async fn the_server_can_be_addressed_by_any_host_name() {
    let app = TestApp::new();
    let token = app.connect_assistant(UserId::from(1), "view").await;

    for host in ["192.168.1.5:3000", "packrat.lan", "[fd00::5]:3000"] {
        let (status, _) = app
            .send_mcp_with(Some(&token), &[("host", host)], "tools/list", json!({}))
            .await;
        assert_eq!(status, StatusCode::OK, "{host}");
    }
}

#[tokio::test]
async fn a_connected_client_keeps_working_after_a_restart() {
    let app = TestApp::new();
    let token = app.connect_assistant(UserId::from(1), "view").await;
    assert_eq!(status(&app, Some(&token)).await, StatusCode::OK);

    let app = app.restarted(None);

    assert_eq!(status(&app, Some(&token)).await, StatusCode::OK);
}

#[tokio::test]
async fn the_web_app_does_not_hide_the_mcp_server() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("mcp-web-app");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("index.html"), "the web app").unwrap();
    let app = TestApp::with_static_ui(root);
    let token = app.connect_assistant(UserId::from(1), "view").await;

    let (_, _, page) = app
        .send_raw(Method::GET, "/account", None, "text/html", "".into())
        .await;
    assert_eq!(page, b"the web app");

    let (_, reply) = app.send_mcp(Some(&token), "tools/list", json!({})).await;
    assert!(reply["result"]["tools"].is_array());
    assert_eq!(status(&app, None).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unknown_paths_are_not_found_without_the_web_app() {
    let app = TestApp::new();

    for path in ["/nowhere", "/mcp/nowhere", "/api/nowhere"] {
        let (status, _, _) = app
            .send_raw(Method::GET, path, None, "text/html", "".into())
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(status(&app, None).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn database_details_are_not_shown_to_the_assistant() {
    let app = TestApp::new();
    let token = app.connect_assistant(UserId::from(1), "view").await;
    app.store.take_database_down();

    let result = app.call_tool(&token, "list_workspaces", json!({})).await;

    assert_eq!(result["isError"], true);
    assert!(!result.to_string().contains(DATABASE_ERROR));
}
