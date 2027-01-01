mod assets;
mod workspaces;

use rmcp::handler::server::router::tool::ToolRouter;

use super::server::McpServer;

/// Every tool. Each module adds its own router here.
pub fn all() -> ToolRouter<McpServer> {
    McpServer::workspace_tools() + McpServer::find_asset_tools()
}

/// Logs the detail and returns the message for the assistant.
fn internal_error(err: impl std::fmt::Display) -> String {
    tracing::error!(error = %err, "tool call failed");
    "Packrat had a problem. Try again later.".to_string()
}
