use packrat_application::list_tenants_for_user;
use packrat_domain::tenant::Tenant;
use rmcp::handler::server::wrapper::Json;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Serialize;

use super::internal_error;
use crate::mcp::caller::Caller;
use crate::mcp::server::McpServer;

#[derive(Serialize, JsonSchema)]
struct Workspace {
    id: i64,
    name: String,
}

impl From<Tenant> for Workspace {
    fn from(tenant: Tenant) -> Self {
        Self {
            id: tenant.id.into(),
            name: tenant.name.into(),
        }
    }
}

#[derive(Serialize, JsonSchema)]
struct Workspaces {
    workspaces: Vec<Workspace>,
}

#[tool_router(router = workspace_tools, vis = "pub(super)")]
impl McpServer {
    #[tool(
        description = "List the workspaces the person belongs to, with their IDs. A workspace is a separate inventory of assets.",
        annotations(read_only_hint = true)
    )]
    async fn list_workspaces(&self, Caller(token): Caller) -> Result<Json<Workspaces>, String> {
        let tenants = list_tenants_for_user(self.state.tenant_query.as_ref(), token.user_id)
            .await
            .map_err(internal_error)?;
        Ok(Json(Workspaces {
            workspaces: tenants.into_iter().map(Workspace::from).collect(),
        }))
    }
}
