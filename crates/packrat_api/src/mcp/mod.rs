//! The MCP server at `/mcp`, which lets an AI assistant act for a person through an access token.

mod caller;
mod server;
mod tools;

use std::sync::Arc;

use axum::Router;
use axum::middleware::from_fn_with_state;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::middleware::require_access_token;
use crate::state::AppState;
use server::McpServer;

pub fn router(state: AppState) -> Router {
    // Any host is fine: people use LAN addresses, and a DNS rebinding page has no access token.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .disable_allowed_hosts();
    let server = McpServer::new(state.clone());
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .route_service("/mcp", service)
        .route_layer(from_fn_with_state(state, require_access_token))
}
