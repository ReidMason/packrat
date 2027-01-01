mod assets;
mod create_asset;
mod edit_asset;
mod move_asset;
mod workspaces;

use packrat_domain::PermissionSlug;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::Tool;
use serde::{Deserialize, Deserializer};

use super::server::McpServer;

/// Every tool. Each module adds its own router here.
pub fn all() -> ToolRouter<McpServer> {
    McpServer::workspace_tools()
        + McpServer::find_asset_tools()
        + McpServer::create_asset_tools()
        + McpServer::edit_asset_tools()
        + McpServer::move_asset_tools()
}

/// What a token must allow for the tool to be offered. Unmarked tools count as writes.
pub fn permission_for(tool: &Tool) -> PermissionSlug {
    let read_only = tool.annotations.as_ref().and_then(|a| a.read_only_hint);
    if read_only == Some(true) {
        PermissionSlug::AssetsRead
    } else {
        PermissionSlug::AssetsWrite
    }
}

/// Makes serde refuse a missing field, which it would otherwise read as null.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}

/// Logs the detail and returns the message for the assistant.
fn internal_error(err: impl std::fmt::Display) -> String {
    tracing::error!(error = %err, "tool call failed");
    "Packrat had a problem. Try again later.".to_string()
}
