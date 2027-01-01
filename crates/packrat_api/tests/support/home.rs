use axum::http::{Method, StatusCode};
use packrat_domain::PermissionSlug;
use packrat_domain::tenant::TenantId;
use packrat_domain::user::UserId;
use serde_json::{Value, json};

use super::TestApp;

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

    pub async fn add(&self, asset: Value) -> i64 {
        let path = format!("/api/tenants/{}/assets", i64::from(self.id));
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

    /// A tool as the assistant sees it, if it is offered.
    pub async fn tool(&self, name: &str) -> Option<Value> {
        let (_, reply) = self
            .app
            .send_mcp(Some(&self.assistant), "tools/list", json!({}))
            .await;
        let tools = reply["result"]["tools"].as_array().unwrap();
        tools.iter().find(|tool| tool["name"] == name).cloned()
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
