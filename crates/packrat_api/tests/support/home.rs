use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;
use serde_json::{Value, json};

use super::TestApp;

const TOKEN_REFUSAL: &str = "This access token can't be used to change assets.";
const CHANGE_REFUSAL: &str = "This person is not allowed to change assets in the workspace Home.";
const VIEW_REFUSAL: &str = "This person is not allowed to view assets in the workspace Home.";

/// A token's access, what its user may do, and the refusal a write tool gives, if any.
pub type WriteCase = (
    &'static str,
    &'static [PermissionSlug],
    Option<&'static str>,
);

/// Every mix of token access and the user's permission to view and change assets.
pub const WRITE_CASES: [WriteCase; 8] = {
    use PermissionSlug::{AssetsRead, AssetsWrite};
    [
        ("view_and_edit", &[AssetsRead, AssetsWrite], None),
        ("view_and_edit", &[AssetsWrite], Some(VIEW_REFUSAL)),
        ("view_and_edit", &[AssetsRead], Some(CHANGE_REFUSAL)),
        ("view_and_edit", &[], Some(CHANGE_REFUSAL)),
        ("view", &[AssetsRead, AssetsWrite], Some(TOKEN_REFUSAL)),
        ("view", &[AssetsWrite], Some(TOKEN_REFUSAL)),
        ("view", &[AssetsRead], Some(TOKEN_REFUSAL)),
        ("view", &[], Some(TOKEN_REFUSAL)),
    ]
};

/// Ann's workspace, "Home", with an assistant connected to it.
pub struct Home {
    pub app: TestApp,
    pub id: TenantId,
    pub session: String,
    pub assistant: String,
}

impl Home {
    pub async fn new(access: &str) -> Self {
        let app = TestApp::new();
        let ann = UserId::from(1);
        let id = app.store.add_workspace("Home");
        app.store.set_member(id, ann, &PermissionSlug::ALL);
        let session = app.sign_in_as(ann);
        let assistant = app.connect_assistant(ann, access).await;
        Self {
            app,
            id,
            session,
            assistant,
        }
    }

    /// Changes what Ann may do here.
    pub fn allow(&self, permissions: &[PermissionSlug]) {
        let ann = UserId::from(1);
        self.app.store.set_member(self.id, ann, permissions);
    }

    pub async fn add(&self, asset: Value) -> i64 {
        self.add_to(self.id, asset).await
    }

    /// Adds a container to another of Ann's workspaces.
    pub async fn add_container_elsewhere(&self) -> i64 {
        let garage = self.app.store.add_workspace("Garage");
        let ann = UserId::from(1);
        self.app.store.set_member(garage, ann, &PermissionSlug::ALL);
        self.add_to(garage, json!({ "name": "Shelf", "is_container": true }))
            .await
    }

    async fn add_to(&self, workspace: TenantId, asset: Value) -> i64 {
        let path = format!("/api/tenants/{}/assets", i64::from(workspace));
        let (status, body) = self
            .app
            .send(Method::POST, &path, Some(&self.session), asset)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["data"]["id"].as_i64().unwrap()
    }

    pub async fn add_container(&self, name: &str, location: Option<i64>) -> i64 {
        self.add(json!({ "name": name, "is_container": true, "parent_id": location }))
            .await
    }

    /// Calls a tool as the assistant, in this workspace.
    pub async fn call(&self, tool: &str, mut arguments: Value) -> Value {
        arguments["workspace_id"] = i64::from(self.id).into();
        self.app.call_tool(&self.assistant, tool, arguments).await
    }

    /// Every tool the assistant is offered.
    pub async fn tools(&self) -> Vec<Value> {
        let (_, reply) = self
            .app
            .send_mcp(Some(&self.assistant), "tools/list", json!({}))
            .await;
        reply["result"]["tools"].as_array().unwrap().clone()
    }

    /// A tool as the assistant sees it, if it is offered.
    pub async fn tool(&self, name: &str) -> Option<Value> {
        let mut tools = self.tools().await.into_iter();
        tools.find(|tool| tool["name"] == name)
    }

    pub async fn search(&self, text: &str) -> Value {
        self.call("search_assets", json!({ "text": text })).await
    }

    pub async fn get(&self, asset: i64) -> Value {
        self.call("get_asset", json!({ "asset_id": asset })).await
    }

    pub async fn delete(&self, asset: i64) {
        let path = format!("/api/tenants/{}/assets/{asset}", i64::from(self.id));
        let (status, _) = self
            .app
            .send(Method::DELETE, &path, Some(&self.session), Value::Null)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}

/// The message of a tool error.
pub fn refusal(result: &Value) -> &str {
    assert_eq!(result["isError"], true, "{result}");
    result["content"][0]["text"].as_str().unwrap()
}

pub fn no_container(id: i64) -> String {
    format!(
        "There is no container with ID {id} in the workspace Home. Search for it to find its ID."
    )
}
